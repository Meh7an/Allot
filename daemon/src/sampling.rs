//! The sampling thread and the task that turns its samples into snapshots and ledger ticks.

use std::{
    collections::{HashMap, VecDeque},
    thread,
    time::{Duration, Instant},
};

use allot_core::{
    binding::{self, BindOutcome},
    gaps,
    idle::{IdleWatch, QUICK_OVERRUN_MS, quick_overruns},
    ledger::Ledger,
    process::ProcessTable,
    resize::{ResizeRule, ResizeWatch},
    sampler::{RawSample, Sampler, SnapshotBuilder},
    unleased::{Raised, UnleasedRule, UnleasedWatch},
    work::WorkWatch,
};
use allot_shared::types::{
    BoundProcess, EndCause, Holder, JobRun, Lease, LeaseBinding, LeaseId, LeaseState, SessionKey,
};
use anyhow::Context;
use tokio::sync::{mpsc, watch};

use crate::{
    automatic,
    db::repo,
    routes,
    state::{AppState, Latest, now_ms},
};

/// Once-a-second CPU loads the flyout's sparkline shows.
const CPU_HISTORY: usize = 24;

/// Whether the sampler measures sessions through holder jobs, so a holder outside a strict
/// job leaves its session's measurement incomplete.
const HOLDER_JOBS: bool = cfg!(windows);

/// What the sampling thread tells the sampler before each sample.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tracked {
    /// The live sessions' holders.
    pub holders: Vec<Holder>,
    /// `windows.strict_jobs`: whether holders tracked from now on get a strict job.
    pub strict_jobs: bool,
}

impl Tracked {
    /// No holders yet, with the strictness `state`'s settings ask for.
    pub fn initial(state: &AppState) -> Self {
        Self {
            holders: Vec::new(),
            strict_jobs: state.settings().config.windows.strict_jobs,
        }
    }
}

/// Creates the sampler on the sampling thread. The Windows sampler holds PDH handles that
/// cannot move between threads, so it must be built where it is used.
pub type SamplerFactory = Box<dyn FnOnce() -> allot_shared::Result<Box<dyn Sampler>> + Send>;

type SampleResult = allot_shared::Result<RawSample>;

/// Starts the sampling thread. It samples every `interval` until the receiver is dropped, and
/// before each sample hands the sampler the latest `tracked` holders and job strictness.
///
/// # Errors
///
/// Fails when the OS refuses to start the thread.
pub fn spawn_sampler(
    factory: SamplerFactory,
    interval: Duration,
    tracked: watch::Receiver<Tracked>,
) -> anyhow::Result<mpsc::Receiver<SampleResult>> {
    let (sender, receiver) = mpsc::channel(4);
    thread::Builder::new()
        .name("allot-sampler".into())
        .spawn(move || {
            let mut sampler = match factory() {
                Ok(sampler) => sampler,
                Err(error) => {
                    // If the receiver is gone the daemon is shutting down anyway.
                    let _ = sender.blocking_send(Err(error));
                    return;
                }
            };
            let mut next = Instant::now();
            loop {
                next += interval;
                thread::sleep(next.saturating_duration_since(Instant::now()));
                let latest = tracked.borrow().clone();
                sampler.set_strict_jobs(latest.strict_jobs);
                sampler.track_holders(&latest.holders);
                if sender.blocking_send(sampler.sample()).is_err() {
                    return;
                }
            }
        })
        .context("starting the sampling thread")?;
    Ok(receiver)
}

/// Folds samples into snapshots, ticks the ledger, finds the processes of bound commands, resizes
/// running leases to what they measure, and ends leases their holder forgot after each
/// one, until the sampling thread stops. Sends the
/// live sessions' holders and the job strictness to the sampling thread through `tracked`.
pub async fn run(
    state: AppState,
    mut samples: mpsc::Receiver<SampleResult>,
    tracked: watch::Sender<Tracked>,
) {
    let mut builder = SnapshotBuilder::new();
    let mut cpu_history = VecDeque::with_capacity(CPU_HISTORY);
    let mut watches = Watches::default();
    while let Some(sample) = samples.recv().await {
        match sample {
            Ok(raw) => {
                let holders =
                    ingest(&state, &mut builder, &mut cpu_history, &mut watches, raw).await;
                tracked.send_replace(Tracked {
                    holders,
                    strict_jobs: state.settings().config.windows.strict_jobs,
                });
            }
            Err(error) => tracing::warn!("sampling failed: {error}"),
        }
    }
    tracing::warn!("sampling stopped");
}

/// What the sampling task remembers about sessions between samples.
#[derive(Debug, Default)]
struct Watches {
    idle: IdleWatch,
    unleased: UnleasedWatch,
    resize: ResizeWatch,
    work: WorkWatch,
}

async fn ingest(
    state: &AppState,
    builder: &mut SnapshotBuilder,
    cpu_history: &mut VecDeque<f32>,
    watches: &mut Watches,
    raw: RawSample,
) -> Vec<Holder> {
    let mut processes = ProcessTable::at(&raw.processes, raw.taken_at_ms);
    let sessions = state.live_sessions(&processes);
    // Before anything looks for a command's process.
    watches.work.observe(&mut processes, &sessions);
    let snapshot = {
        let ledger = state.ledger.lock().await;
        let mut leased = scoped_sessions(ledger.leases(), state.scopes.members());
        leased.extend(guarded_sessions(ledger.leases(), &processes));
        let mut snapshot = builder.build_leased(raw, &sessions, leased);
        gaps::fill_gaps(
            &mut snapshot.sessions,
            ledger.leases(),
            &processes,
            now_ms(),
            HOLDER_JOBS,
        );
        snapshot
    };
    if cpu_history.len() == CPU_HISTORY {
        cpu_history.pop_front();
    }
    cpu_history.push_back(snapshot.cpu.usage_pct.avg_1s);
    state.set_latest(Latest {
        snapshot,
        processes,
        cpu_history_pct: cpu_history.iter().copied().collect(),
    });
    let mut ledger = state.ledger.lock().await;
    let (usages, readings): (Vec<_>, Vec<_>) = state
        .scopes
        .usage()
        .into_iter()
        .map(|(id, usage, memory)| ((id, usage), (id, memory)))
        .unzip();
    ledger.observe_scopes(&usages);
    if let Some(latest) = state.latest() {
        state
            .memory
            .sample(ledger.leases(), &latest.snapshot.sessions, readings);
    }
    if let Err(error) = state.tick(&mut ledger).await {
        tracing::error!("persisting lease transitions failed: {error:#}");
    }
    if let Err(error) = rebind(state, &mut ledger).await {
        tracing::error!("persisting command bindings failed: {error:#}");
    }
    let mut runs = match follow_calls(state, &mut ledger).await {
        Ok(runs) => runs,
        Err(error) => {
            tracing::error!("following automatic leases failed: {error:#}");
            Vec::new()
        }
    };
    if let Err(error) = resize_running(state, &mut ledger, &mut watches.resize).await {
        tracing::error!("resizing leases failed: {error:#}");
    }
    match release_idle(state, &mut ledger, &mut watches.idle).await {
        Ok(idle_runs) => runs.extend(idle_runs),
        Err(error) => tracing::error!("ending idle leases failed: {error:#}"),
    }
    state.scopes.retain(|id| {
        ledger
            .leases()
            .iter()
            .any(|lease| lease.id == id && lease.state == LeaseState::Active)
    });
    let raised = unleased_load(state, &ledger, &mut watches.unleased);
    drop(ledger);
    for run in runs {
        routes::store_job_run(state, run).await;
    }
    if let Err(error) = store_unleased(state, raised).await {
        tracing::error!("storing unleased-load notices failed: {error:#}");
    }
    // After the store, so a panel that sees a session as told also finds its notice.
    if state.set_unleased(watches.unleased.told().cloned().collect()) {
        state.notify_changes();
    }
    sessions
}

/// The sessions that have been busy with no active lease for `leases.unleased_secs`.
fn unleased_load(state: &AppState, ledger: &Ledger, watch: &mut UnleasedWatch) -> Vec<Raised> {
    let Some(latest) = state.latest() else {
        return Vec::new();
    };
    let leases = &state.settings().config.leases;
    let rule = UnleasedRule {
        cores: leases.unleased_cores,
        hold: Duration::from_secs(leases.unleased_secs),
    };
    watch.observe(ledger.leases(), &latest.snapshot, &rule)
}

/// Stores a notice for each session in `raised`, for its hooks to deliver.
async fn store_unleased(state: &AppState, raised: Vec<Raised>) -> anyhow::Result<()> {
    if raised.is_empty() {
        return Ok(());
    }
    let now = now_ms();
    for Raised { session, load } in raised {
        tracing::info!(
            session = %session.0,
            cores = load.cores,
            since_ms = load.since_ms,
            "unleased load noticed"
        );
        state
            .with_db(move |conn| repo::add_unleased_notice(conn, &session, now, &load))
            .await?;
    }
    state.notify_changes();
    Ok(())
}

/// The session of each process in a lease's scope, from `members` by lease.
fn scoped_sessions(
    leases: &[Lease],
    members: Vec<(LeaseId, Vec<u32>)>,
) -> HashMap<u32, SessionKey> {
    members
        .into_iter()
        .filter_map(|(id, pids)| {
            let lease = leases.iter().find(|lease| lease.id == id)?;
            Some((lease.holder.session.clone(), pids))
        })
        .flat_map(|(session, pids)| pids.into_iter().map(move |pid| (pid, session.clone())))
        .collect()
}

/// The session of each process in the tree of a running `allot guard` of an active lease, the
/// guard included, so a guarded command counts even where its tree no longer reaches the
/// holder.
fn guarded_sessions(leases: &[Lease], table: &ProcessTable) -> HashMap<u32, SessionKey> {
    let mut guarded = HashMap::new();
    let roots = leases
        .iter()
        .filter(|lease| lease.state == LeaseState::Active)
        .flat_map(|lease| {
            lease
                .bindings
                .iter()
                .filter(|binding| binding.guard)
                .filter_map(|binding| binding.root)
                .map(|root| (root, &lease.holder.session))
        });
    for (root, session) in roots {
        if !table.is_running(root.pid, root.start_time) {
            continue;
        }
        let mut pending = vec![(root.pid, root.start_time)];
        while let Some((pid, start_time)) = pending.pop() {
            if guarded.insert(pid, session.clone()).is_some() {
                continue;
            }
            pending.extend(
                table
                    .children_of(pid, start_time)
                    .map(|child| (child.pid, child.start_time)),
            );
        }
    }
    guarded
}

/// Ends, as expired, the active leases whose command has ended and whose holder's session
/// stayed idle for `leases.idle_release_secs`, and the quick leases still active after
/// [`QUICK_OVERRUN_MS`], and returns their history rows to store. An idle lease's row ends
/// when the session went idle, so the forgotten minutes do not count as run time; an overrun
/// quick lease's row ends now, so history learns the command is not quick. An automatic lease
/// has none.
async fn release_idle(
    state: &AppState,
    ledger: &mut Ledger,
    idle: &mut IdleWatch,
) -> anyhow::Result<Vec<JobRun>> {
    let Some(latest) = state.latest() else {
        return Ok(Vec::new());
    };
    let after_secs = state.settings().config.leases.idle_release_secs;
    let now = now_ms();
    let mut due: Vec<(LeaseId, i64, String)> = idle
        .observe(
            ledger.leases(),
            &latest.snapshot,
            &latest.processes,
            Duration::from_secs(after_secs),
            &ledger.held_while_idle(),
        )
        .into_iter()
        .map(|(id, since_ms)| {
            let reason = format!("no command running and the session idle for {after_secs}s");
            (id, since_ms, reason)
        })
        .collect();
    let overrun_secs = QUICK_OVERRUN_MS / 1_000;
    for id in quick_overruns(ledger.leases(), now) {
        if due.iter().all(|(ended, ..)| *ended != id) {
            let reason = format!("quick lease still active after {overrun_secs}s");
            due.push((id, now, reason));
        }
    }
    if due.is_empty() {
        return Ok(Vec::new());
    }
    let mut runs = Vec::new();
    for (id, run_ended_ms, reason) in due {
        let released = ledger.end(id, EndCause::Expired, now)?;
        tracing::info!(lease = id.0, %reason, "lease ended for its holder");
        state
            .with_db(move |conn| repo::end_lease(conn, id, EndCause::Expired, now, &reason))
            .await?;
        // Whether an automatic lease's command ran, and to its end, is unknown here.
        let run = released.run.as_ref();
        if let Some(run) = run.filter(|_| released.lease.automatic.is_none()) {
            runs.push(routes::job_run(
                state,
                &released.lease,
                run,
                EndCause::Expired,
                run_ended_ms,
            ));
        }
    }
    state.notify_changes();
    // The freed room may let queued leases start right away.
    state.tick(ledger).await?;
    Ok(runs)
}

/// Lowers the active leases whose use settled below their reservation for a whole window and
/// grows those that used more cores or RAM than they hold into room the queue does not wait for,
/// stores each resize with its notice, and ticks so the queue gets lowered room at once.
async fn resize_running(
    state: &AppState,
    ledger: &mut Ledger,
    watch: &mut ResizeWatch,
) -> anyhow::Result<()> {
    let Some(latest) = state.latest() else {
        return Ok(());
    };
    let rule = ResizeRule::from_config(&state.settings().config.resize);
    let proposals = watch.observe(
        ledger.leases(),
        &latest.snapshot,
        &latest.processes,
        |id| state.memory.get(id),
        rule.as_ref(),
    );
    let now = now_ms();
    let mut resized = false;
    for proposal in proposals {
        let id = proposal.id;
        let resize = ledger.resize(id, &proposal.to, &proposal.measured, &latest.snapshot, now)?;
        // A grow the room leaves no space for is checked again one interval later.
        let Some(resize) = resize else {
            continue;
        };
        tracing::info!(
            lease = id.0,
            from_cores = resize.from_cores,
            to_cores = resize.to_cores,
            measured_cores = resize.measured_cores,
            from_ram_mb = resize.from_ram_mb,
            to_ram_mb = resize.to_ram_mb,
            measured_ram_mb = resize.measured_ram_mb,
            "lease resized"
        );
        state
            .with_db(move |conn| repo::resize_lease(conn, id, &resize))
            .await?;
        resized = true;
    }
    if !resized {
        return Ok(());
    }
    state.notify_changes();
    state.tick(ledger).await?;
    Ok(())
}

/// Finds the commands of the active automatic leases in the latest sample and ends the leases
/// whose command is over; returns their history rows to store.
async fn follow_calls(state: &AppState, ledger: &mut Ledger) -> anyhow::Result<Vec<JobRun>> {
    let Some(latest) = state.latest() else {
        return Ok(Vec::new());
    };
    automatic::follow(state, ledger, &latest).await
}

/// Stores the root processes the latest sample shows for the commands bound to each active
/// lease that is not automatic, and drops the commands that ended. A lease keeps its newest report even after its
/// command ended, so a hook can still tell which lease covered the call.
async fn rebind(state: &AppState, ledger: &mut Ledger) -> anyhow::Result<()> {
    let Some(latest) = state.latest() else {
        return Ok(());
    };
    let now = now_ms();
    let changes = resolved_bindings(ledger.leases(), &latest.processes, now);
    for (id, bindings) in changes {
        let before: Vec<LeaseBinding> = ledger
            .leases()
            .iter()
            .find(|lease| lease.id == id)
            .map(|lease| lease.bindings.clone())
            .unwrap_or_default();
        let lease = ledger.set_bindings(id, bindings.clone())?;
        for (bound, root) in bindings
            .iter()
            .filter_map(|bound| Some((bound, bound.root?)))
        {
            let known = before.iter().any(|earlier| {
                earlier.tool_use_id == bound.tool_use_id && earlier.root == Some(root)
            });
            if !known {
                tracing::info!(lease = id.0, pid = root.pid, "command process found");
                // The lease's job, made at the grant, holds nothing an older shell does.
                if automatic::started_before_grant(lease, root) {
                    state.memory.doubt(id);
                }
            }
        }
        state
            .with_db(move |conn| repo::set_bindings(conn, id, &bindings))
            .await?;
    }
    Ok(())
}

/// The new bindings of each active lease of `leases` whose bindings `table` changes at `now_ms`.
/// Automatic leases are left to [`automatic::follow`], though what they run is taken.
///
/// Reports are resolved earliest first, and a root one takes is taken for the rest, so two
/// reports a moment apart never bind the same process. Ended commands are dropped, except the
/// newest tool call, which the post-tool hook and the notice still look up.
fn resolved_bindings(
    leases: &[Lease],
    table: &ProcessTable,
    now_ms: i64,
) -> Vec<(LeaseId, Vec<LeaseBinding>)> {
    let mut reports: Vec<(usize, usize)> = leases
        .iter()
        .enumerate()
        .filter(|(_, lease)| lease.state == LeaseState::Active && lease.automatic.is_none())
        .flat_map(|(at, lease)| (0..lease.bindings.len()).map(move |nth| (at, nth)))
        .collect();
    reports.sort_by_key(|&(at, nth)| (leases[at].bindings[nth].bound_at_ms, at, nth));
    let mut outcomes: Vec<Vec<Option<BindOutcome>>> = leases
        .iter()
        .map(|lease| vec![None; lease.bindings.len()])
        .collect();
    let mut found: Vec<BoundProcess> = Vec::new();
    for (at, nth) in reports {
        let lease = &leases[at];
        let current = &lease.bindings[nth];
        let mut claims = binding::Claims::of(leases, lease, current);
        claims.taken.extend(found.iter().copied());
        let outcome = binding::resolve(current, &lease.holder, table, now_ms, &claims);
        if let BindOutcome::Bound(root) = outcome
            && current.root != Some(root)
        {
            found.push(root);
        }
        outcomes[at][nth] = Some(outcome);
    }
    leases
        .iter()
        .zip(outcomes)
        .filter(|(lease, _)| lease.state == LeaseState::Active && lease.automatic.is_none())
        .filter_map(|(lease, outcomes)| {
            let newest = lease.bindings.iter().rposition(|binding| !binding.guard);
            let next: Vec<LeaseBinding> = lease
                .bindings
                .iter()
                .zip(outcomes)
                .enumerate()
                .filter_map(|(nth, (current, outcome))| match outcome {
                    Some(BindOutcome::Bound(root)) => Some(LeaseBinding {
                        root: Some(root),
                        ..current.clone()
                    }),
                    Some(BindOutcome::Ended) if Some(nth) != newest => None,
                    _ => Some(current.clone()),
                })
                .collect();
            (next != lease.bindings).then_some((lease.id, next))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use allot_core::sampler::RawProcess;
    use allot_shared::types::{Holder, JobProfile, LeaseKind, ResourceUsage, SessionKey};

    use super::*;

    const HOLDER_PID: u32 = 10;
    /// A sample at 200 s, long after every report below.
    const NOW_MS: i64 = 200_000;

    fn process(pid: u32, parent_pid: Option<u32>, name: &str, start_time: u64) -> RawProcess {
        RawProcess {
            pid,
            parent_pid,
            name: name.into(),
            exe: None,
            start_time,
            usage: ResourceUsage::default(),
            job: None,
            session_id: None,
            shell: None,
        }
    }

    /// The holder and its children started at `starts` seconds, as PIDs 20, 21 and so on.
    fn table(starts: &[u64]) -> ProcessTable {
        let mut processes = vec![process(HOLDER_PID, None, "claude.exe", 50)];
        processes.extend(
            (20..)
                .zip(starts)
                .map(|(pid, &start)| process(pid, Some(HOLDER_PID), "bash.exe", start)),
        );
        // Every shell runs a program.
        let programs: Vec<RawProcess> = processes
            .iter()
            .filter(|process| process.parent_pid == Some(HOLDER_PID))
            .map(|shell| {
                let pid = shell.pid + 1_000;
                process(pid, Some(shell.pid), "git.exe", shell.start_time)
            })
            .collect();
        processes.extend(programs);
        ProcessTable::new(&processes)
    }

    fn reported(tool_use_id: &str, bound_at_ms: i64, root: Option<u32>) -> LeaseBinding {
        LeaseBinding {
            tool_use_id: tool_use_id.into(),
            bound_at_ms,
            root: root.map(|pid| BoundProcess {
                pid,
                start_time: u64::try_from(bound_at_ms / 1_000).unwrap(),
            }),
            guard: false,
            ended: false,
        }
    }

    fn lease(id: i64, bindings: Vec<LeaseBinding>) -> Lease {
        Lease {
            id: LeaseId(id),
            holder: Holder {
                session: SessionKey("s".into()),
                pid: HOLDER_PID,
                pid_start_time: 50,
            },
            kind: LeaseKind::Normal,
            state: LeaseState::Active,
            class: None,
            profile: JobProfile {
                cores: 4.0,
                ram_mb: 0,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 300,
            },
            label: format!("job {id}"),
            cwd: String::new(),
            requested_at_ms: 0,
            granted_at_ms: Some(0),
            ended_at_ms: None,
            expires_at_ms: NOW_MS + 60_000,
            end_cause: None,
            bindings,
            asked_cores: None,
            asked_ram_mb: None,
            min_cores: None,
            min_ram_mb: None,
            declared_cores: None,
            resizes: Vec::new(),
            resize_hold: None,
            isolation: None,
            automatic: None,
        }
    }

    #[test]
    fn test_scoped_sessions_names_the_holder_of_each_scope() {
        let leases = [lease(1, Vec::new())];
        let members = vec![(LeaseId(1), vec![300, 301]), (LeaseId(9), vec![400])];
        let scoped = scoped_sessions(&leases, members);
        assert_eq!(scoped.len(), 2);
        assert_eq!(scoped[&301], leases[0].holder.session);
    }

    #[test]
    fn test_resolved_bindings_drop_ended_commands_but_keep_the_newest_report() {
        // A script still runs as PID 20; a quick command and the newest report have ended.
        let leases = [lease(
            1,
            vec![
                reported("script", 100_000, Some(20)),
                reported("quick", 150_000, None),
                reported("newest", 160_000, Some(99)),
            ],
        )];
        let changes = resolved_bindings(&leases, &table(&[100]), NOW_MS);
        assert_eq!(
            changes,
            [(
                LeaseId(1),
                vec![
                    reported("script", 100_000, Some(20)),
                    reported("newest", 160_000, Some(99)),
                ]
            )]
        );
    }

    #[test]
    fn test_resolved_bindings_give_reports_a_moment_apart_their_own_roots() {
        // Two calls of the same lease and one of another lease, each started its shell.
        let leases = [
            lease(
                1,
                vec![reported("a", 190_200, None), reported("b", 190_600, None)],
            ),
            lease(2, vec![reported("c", 195_500, None)]),
        ];
        let changes = resolved_bindings(&leases, &table(&[190, 190, 195]), NOW_MS);
        let roots: Vec<(LeaseId, Vec<Option<u32>>)> = changes
            .into_iter()
            .map(|(id, bindings)| {
                let pids = bindings
                    .iter()
                    .map(|binding| binding.root.map(|root| root.pid))
                    .collect();
                (id, pids)
            })
            .collect();
        assert_eq!(
            roots,
            [
                (LeaseId(1), vec![Some(20), Some(21)]),
                (LeaseId(2), vec![Some(22)]),
            ]
        );
    }

    #[test]
    fn test_resolved_bindings_change_nothing_while_every_root_runs() {
        let leases = [lease(1, vec![reported("script", 100_000, Some(20))])];
        assert!(resolved_bindings(&leases, &table(&[100]), NOW_MS).is_empty());
    }

    fn guard(pid: u32, start_time: u64, bound_at_ms: i64) -> LeaseBinding {
        LeaseBinding::guard(BoundProcess { pid, start_time }, bound_at_ms)
    }

    #[test]
    fn test_resolved_bindings_drop_an_ended_guard_and_keep_the_newest_tool_call() {
        // The script call still runs as PID 20; a guard it ran has exited.
        let leases = [lease(
            1,
            vec![
                reported("script", 100_000, Some(20)),
                guard(30, 150, 150_000),
            ],
        )];
        let changes = resolved_bindings(&leases, &table(&[100]), NOW_MS);
        assert_eq!(
            changes,
            [(LeaseId(1), vec![reported("script", 100_000, Some(20))])]
        );
    }

    #[test]
    fn test_guarded_sessions_take_the_guard_tree_of_active_leases_only() {
        // A cut script (no parent) runs guard 30 with a build 31 and its child 32.
        let processes = [
            process(HOLDER_PID, None, "claude.exe", 50),
            process(29, None, "bash.exe", 150),
            process(30, Some(29), "allot.exe", 150),
            process(31, Some(30), "cargo.exe", 151),
            process(32, Some(31), "rustc.exe", 152),
            process(40, None, "allot.exe", 160),
        ];
        let table = ProcessTable::new(&processes);
        let mut ended = lease(2, vec![guard(40, 160, 160_000)]);
        ended.state = LeaseState::Released;
        let leases = [
            lease(1, vec![guard(30, 150, 150_000), guard(35, 150, 150_500)]),
            ended,
        ];
        let guarded = guarded_sessions(&leases, &table);
        let mut pids: Vec<u32> = guarded.keys().copied().collect();
        pids.sort_unstable();
        assert_eq!(pids, [30, 31, 32]);
        assert_eq!(guarded[&32], SessionKey("s".into()));
    }
}
