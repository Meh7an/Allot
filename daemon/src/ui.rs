//! The tray flyout's whole view, built from the ledger, the latest sample, and the database.

use std::collections::HashMap;

use allot_core::{admission, ancestry::ProcessNode, binding, history};
use allot_shared::{
    api::{HealthResponse, Verdict},
    types::{Holder, Lease, LeaseId, LeaseState, SessionKey, Snapshot},
    ui::{
        ActiveJob, CpuMeter, EndedLease, GpuMeter, HostProcess, JobProcess, Meters, Notice,
        QueuedJob, RamMeter, RecentRun, SessionNotice, UiSession, UiState,
    },
};

use crate::{
    db::repo,
    error::AppError,
    routes::{ESTIMATE_SCAN, cwd_openable},
    state::{AppState, Latest, now_ms},
    updates,
};

/// Finished runs the idle flyout lists.
const RECENT_RUNS: u32 = 5;

/// Notices the flyout keeps, delivered or not: this many kills and removals, and this many of
/// every kind.
const RECENT_NOTICES: u32 = 20;

/// How far back the flyout hears about ended leases: long enough to hold their cards, and to
/// cover a tray app that polls every 5 s while closed.
const ENDED_WINDOW_MS: i64 = 60_000;

/// Ended leases the flyout gets at most, so a burst can't make the answer grow without bound.
const ENDED_LIMIT: u32 = 100;

/// What `GET /ui/state` reads from the database.
struct Stored {
    first_session_at_ms: Option<i64>,
    cwds: HashMap<SessionKey, String>,
    unleased: HashMap<SessionKey, SessionNotice>,
    recent: Vec<RecentRun>,
    notices: Vec<Notice>,
    session_notices: Vec<SessionNotice>,
    ended: Vec<EndedLease>,
}

/// Builds the flyout's state with `service` describing the daemon.
///
/// # Errors
///
/// [`AppError::Unavailable`] before the first sample, and an internal error when the database
/// cannot be read.
pub async fn ui_state(state: &AppState, service: HealthResponse) -> Result<UiState, AppError> {
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    let now = now_ms();
    let (tracked, mut verdicts, quiet) = {
        let ledger = state.ledger.lock().await;
        let verdicts: HashMap<LeaseId, Verdict> = ledger
            .leases()
            .iter()
            .filter(|lease| lease.state == LeaseState::Queued)
            .filter_map(|lease| {
                let verdict = ledger.verdict_for(lease.id, &latest.snapshot, now)?;
                Some((lease.id, verdict))
            })
            .collect();
        let quiet: HashMap<LeaseId, bool> = ledger
            .leases()
            .iter()
            .filter_map(|lease| Some((lease.id, ledger.quiet_at_start(lease.id)?)))
            .collect();
        (ledger.leases().to_vec(), verdicts, quiet)
    };

    let sessions: Vec<SessionKey> = latest
        .snapshot
        .sessions
        .iter()
        .map(|usage| usage.holder.session.clone())
        .collect();
    let told = state.unleased();
    let mut stored = state
        .with_db(move |conn| {
            let mut cwds = HashMap::new();
            let mut unleased = HashMap::new();
            for session in sessions {
                if let Some(cwd) = repo::latest_cwd(conn, &session)? {
                    cwds.insert(session.clone(), cwd);
                }
                if told.contains(&session)
                    && let Some(notice) = repo::latest_unleased_notice(conn, &session)?
                {
                    unleased.insert(session, notice);
                }
            }
            Ok(Stored {
                first_session_at_ms: repo::first_session_at_ms(conn)?,
                cwds,
                unleased,
                recent: repo::recent_runs(conn, RECENT_RUNS, ESTIMATE_SCAN, history::stats)?,
                notices: repo::recent_notices(conn, RECENT_NOTICES)?,
                session_notices: repo::recent_session_notices(conn, RECENT_NOTICES)?,
                ended: repo::recently_ended(conn, now - ENDED_WINDOW_MS, ENDED_LIMIT)?,
            })
        })
        .await?;

    let mut active: Vec<&Lease> = tracked
        .iter()
        .filter(|lease| lease.state == LeaseState::Active)
        .collect();
    active.sort_by_key(|lease| (lease.granted_at_ms, lease.id));
    let holders: Vec<&Holder> = active.iter().map(|lease| &lease.holder).collect();
    let host_chains = state.host_chains(&holders, &latest.processes);
    for run in &mut stored.recent {
        run.cwd_openable = cwd_openable(&run.cwd);
    }
    let queue = tracked
        .iter()
        .filter(|lease| lease.state == LeaseState::Queued)
        .zip(1..)
        .map(|(lease, position)| QueuedJob {
            lease: lease.clone(),
            position,
            verdict: verdicts.remove(&lease.id).unwrap_or_else(unexplained),
        })
        .collect();
    let headroom_pct = state.settings().config.admission.headroom_pct;

    Ok(UiState {
        generated_at_ms: now,
        service,
        first_session_at_ms: stored.first_session_at_ms,
        sessions: latest
            .snapshot
            .sessions
            .iter()
            .map(|usage| {
                let cwd = stored.cwds.remove(&usage.holder.session);
                UiSession {
                    session: usage.holder.session.clone(),
                    cwd_openable: cwd.as_deref().is_some_and(cwd_openable),
                    cwd,
                    usage: usage.usage,
                    unleased: stored.unleased.remove(&usage.holder.session),
                    gaps: usage.gaps.clone(),
                }
            })
            .collect(),
        active: active
            .iter()
            .zip(host_chains)
            .map(|(lease, chain)| ActiveJob {
                lease: (*lease).clone(),
                process: job_process(lease, &latest),
                quiet_at_start: quiet.get(&lease.id).copied(),
                memory: state.memory.get(lease.id),
                host_chain: chain.into_iter().map(host_process).collect(),
            })
            .collect(),
        queue,
        meters: meters(&latest, &active, headroom_pct),
        recent: stored.recent,
        notices: stored.notices,
        ended: stored.ended,
        update: Some(updates::status(state)),
        session_notices: stored.session_notices,
    })
}

/// The process the flyout shows for an active lease: the busiest process of its bound trees,
/// or a root while they are idle; without a running bound tree, the session's busiest
/// process, which a kill never targets.
fn job_process(lease: &Lease, latest: &Latest) -> Option<JobProcess> {
    let table = &latest.processes;
    let cores: HashMap<u32, f32> = latest
        .snapshot
        .sessions
        .iter()
        .filter(|usage| usage.holder.session == lease.holder.session)
        .flat_map(|usage| &usage.processes)
        .map(|process| (process.pid, process.usage.cores))
        .collect();
    let load = |node: &ProcessNode| cores.get(&node.pid).copied().unwrap_or(0.0);

    let shown = lease
        .bindings
        .iter()
        .filter_map(|binding| binding.root)
        .filter(|root| table.is_running(root.pid, root.start_time))
        .filter_map(|root| table.get(root.pid))
        .map(|root| {
            let tree = Holder {
                session: lease.holder.session.clone(),
                pid: root.pid,
                pid_start_time: root.start_time,
            };
            binding::busiest_descendant(&tree, table, load).unwrap_or(root)
        })
        .max_by(|one, other| load(one).total_cmp(&load(other)));
    if let Some(shown) = shown {
        return Some(job_process_of(shown, true));
    }
    binding::busiest_descendant(&lease.holder, table, load).map(|node| job_process_of(node, false))
}

fn job_process_of(node: &ProcessNode, bound: bool) -> JobProcess {
    JobProcess {
        pid: node.pid,
        name: node.name.clone(),
        exe: node.exe.clone(),
        bound,
    }
}

fn host_process(node: ProcessNode) -> HostProcess {
    HostProcess {
        pid: node.pid,
        start_time: node.start_time,
        name: node.name,
        exe: node.exe,
    }
}

/// A queued lease the ledger stopped tracking between the two reads.
fn unexplained() -> Verdict {
    Verdict {
        fits: false,
        reasons: Vec::new(),
        wait_estimate_secs: None,
        benchmark: None,
    }
}

fn meters(latest: &Latest, active: &[&Lease], headroom_pct: f32) -> Meters {
    let snapshot: &Snapshot = &latest.snapshot;
    let reserved_cores = active.iter().map(|lease| lease.profile.cores).sum();
    let reserved_mb = active.iter().map(|lease| lease.profile.ram_mb).sum();
    let reserved_gpu_pct = active.iter().map(|lease| lease.profile.gpu_pct).sum();
    let reserved_vram_mb = active.iter().map(|lease| lease.profile.vram_mb).sum();
    // Leases reserve on the adapter the admission engine checks; the others show no share.
    let primary = admission::primary_adapter(&snapshot.gpus).map(|gpu| gpu.luid.as_str());
    Meters {
        headroom_pct,
        cpu: CpuMeter {
            logical_cores: snapshot.cpu.logical_cores,
            usage_pct: snapshot.cpu.usage_pct.avg_1s,
            history_pct: latest.cpu_history_pct.clone(),
            reserved_cores,
        },
        ram: RamMeter {
            total_mb: snapshot.memory.total_mb,
            used_mb: snapshot.memory.used_mb,
            reserved_mb,
        },
        gpus: snapshot
            .gpus
            .iter()
            .map(|gpu| {
                let reserving = Some(gpu.luid.as_str()) == primary;
                GpuMeter {
                    name: gpu.name.clone(),
                    busiest_pct: gpu.engines.busiest(|load| load.avg_1s),
                    vram_used_mb: gpu.dedicated_used_mb,
                    vram_total_mb: gpu.dedicated_total_mb,
                    reserved_pct: if reserving { reserved_gpu_pct } else { 0.0 },
                    reserved_vram_mb: if reserving { reserved_vram_mb } else { 0 },
                    unified_memory: gpu.unified_memory,
                    process_load: gpu.process_load,
                }
            })
            .collect(),
        drives: snapshot.drives.clone(),
    }
}
