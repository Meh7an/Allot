//! Whether a session's measurement may be missing load: the cases where allotd can tell that a
//! running bound command put load where the sampler cannot follow it.
//!
//! Only sessions with a command that runs or may still start get gaps; a session that runs no
//! bound command is measured as well as allotd can, and nothing would act on the flag.

use std::collections::HashSet;

use allot_shared::{
    platform::CONSOLE_HOSTS,
    types::{BoundProcess, GapCause, Holder, Lease, LeaseState, MeasurementGap, SessionUsage},
};

use crate::{binding, process::ProcessTable};

/// Programs that run their load in a VM, a service or a scheduler, outside every session's
/// tree, job and Unix session, compared without `.exe` and ignoring case.
pub const LAUNCHERS: [&str; 10] = [
    "wsl",
    "docker",
    "podman",
    "nerdctl",
    "schtasks",
    "sc",
    "wmic",
    "systemd-run",
    "launchctl",
    "open",
];

/// Sets the gaps of every session in `sessions` from the active `leases` and the processes of
/// `table` at `now_ms`. `holder_jobs` says whether sessions are measured through strict holder
/// jobs here (Windows), whose absence is then a gap of its own.
pub fn fill_gaps(
    sessions: &mut [SessionUsage],
    leases: &[Lease],
    table: &ProcessTable,
    now_ms: i64,
    holder_jobs: bool,
) {
    for session in sessions {
        session.gaps = gaps_of(session, leases, table, now_ms, holder_jobs);
    }
}

fn gaps_of(
    session: &SessionUsage,
    leases: &[Lease],
    table: &ProcessTable,
    now_ms: i64,
    holder_jobs: bool,
) -> Vec<MeasurementGap> {
    let holder = &session.holder;
    if !table.is_running(holder.pid, holder.pid_start_time) {
        return Vec::new();
    }
    let bound: Vec<&Lease> = leases
        .iter()
        .filter(|lease| lease.state == LeaseState::Active && lease.holder.session == holder.session)
        .filter(|lease| binding::command_may_run(lease, leases, table, now_ms))
        .collect();
    if bound.is_empty() {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    if holder_jobs {
        if table.job_of(holder.pid) == Some(job_key(holder)) {
            let roots = bound
                .iter()
                .flat_map(|lease| &lease.bindings)
                .filter_map(|binding| binding.root);
            gaps.extend(left_job(table, holder, roots));
        } else {
            gaps.push(MeasurementGap {
                cause: GapCause::NoHolderJob,
                pid: None,
                name: None,
            });
        }
    }
    gaps.extend(
        session
            .processes
            .iter()
            .filter(|process| is_launcher(&process.name))
            .map(|process| MeasurementGap {
                cause: GapCause::Launcher,
                pid: Some(process.pid),
                name: Some(process.name.clone()),
            }),
    );
    gaps
}

/// The topmost processes below the running `roots` that run outside `holder`'s job. What
/// such a process starts is in no job either, so its descendants are not listed.
fn left_job(
    table: &ProcessTable,
    holder: &Holder,
    roots: impl Iterator<Item = BoundProcess>,
) -> Vec<MeasurementGap> {
    let key = job_key(holder);
    let mut seen = HashSet::new();
    let mut pending: Vec<(u32, u64)> = roots
        .filter(|root| table.is_running(root.pid, root.start_time))
        .map(|root| (root.pid, root.start_time))
        .collect();
    let mut gaps = Vec::new();
    while let Some((pid, start_time)) = pending.pop() {
        if !seen.insert((pid, start_time)) {
            continue;
        }
        let Some(node) = table.get(pid).filter(|node| node.start_time == start_time) else {
            continue;
        };
        let is_console_host = CONSOLE_HOSTS
            .iter()
            .any(|host| node.name.eq_ignore_ascii_case(host));
        if is_console_host {
            continue;
        }
        if table.job_of(pid) != Some(key) {
            gaps.push(MeasurementGap {
                cause: GapCause::LeftJob,
                pid: Some(pid),
                name: Some(node.name.clone()),
            });
            continue;
        }
        pending.extend(
            table
                .children_of(pid, start_time)
                .map(|child| (child.pid, child.start_time)),
        );
    }
    gaps.sort_by_key(|gap| gap.pid);
    gaps
}

fn job_key(holder: &Holder) -> (u32, u64) {
    (holder.pid, holder.pid_start_time)
}

fn is_launcher(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    LAUNCHERS.contains(&stem)
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{LeaseBinding, ProcessUsage, ResourceUsage};

    use super::*;
    use crate::{
        sampler::RawProcess,
        test_support::{active_lease, holder, profile, raw_process, session_usage},
    };

    const SESSION: &str = "a";
    /// The command's root, a `cmd.exe` started at 10 s.
    const ROOT: u32 = 2_000;
    const NOW_MS: i64 = 20_000;

    fn lease() -> Lease {
        Lease {
            bindings: vec![LeaseBinding {
                tool_use_id: "toolu_01".into(),
                bound_at_ms: 10_000,
                root: Some(BoundProcess {
                    pid: ROOT,
                    start_time: 10,
                }),
                guard: false,
                ended: false,
            }],
            ..active_lease(1, SESSION, profile(4.0, 1_024))
        }
    }

    fn in_job(pid: u32, parent_pid: u32, name: &str, start_time: u64) -> RawProcess {
        let holder = holder(SESSION);
        RawProcess {
            job: Some(job_key(&holder)),
            ..raw_process(pid, Some(parent_pid), name, start_time)
        }
    }

    /// The holder in its job, the command's root, and `extra`.
    fn table(holder_in_job: bool, extra: Vec<RawProcess>) -> ProcessTable {
        let holder = holder(SESSION);
        let mut processes = vec![
            RawProcess {
                job: holder_in_job.then(|| job_key(&holder)),
                ..raw_process(holder.pid, None, "claude.exe", 1)
            },
            in_job(ROOT, holder.pid, "cmd.exe", 10),
        ];
        processes.extend(extra);
        ProcessTable::new(&processes)
    }

    fn gaps(table: &ProcessTable, leases: &[Lease], holder_jobs: bool) -> Vec<MeasurementGap> {
        let mut sessions = vec![session_usage(SESSION, 1.0)];
        fill_gaps(&mut sessions, leases, table, NOW_MS, holder_jobs);
        sessions.remove(0).gaps
    }

    fn causes(gaps: &[MeasurementGap]) -> Vec<(GapCause, Option<u32>)> {
        gaps.iter().map(|gap| (gap.cause, gap.pid)).collect()
    }

    #[test]
    fn test_fill_gaps_none_while_the_command_stays_in_the_job() {
        let table = table(true, vec![in_job(2_001, ROOT, "python.exe", 11)]);
        assert!(gaps(&table, &[lease()], true).is_empty());
    }

    #[test]
    fn test_fill_gaps_flags_a_holder_without_a_job() {
        let table = table(false, Vec::new());
        assert_eq!(
            causes(&gaps(&table, &[lease()], true)),
            [(GapCause::NoHolderJob, None)]
        );
        // Unix measures without holder jobs.
        assert!(gaps(&table, &[lease()], false).is_empty());
    }

    #[test]
    fn test_fill_gaps_flags_the_topmost_process_outside_the_job() {
        let table = table(
            true,
            vec![
                raw_process(2_001, Some(ROOT), "conhost.exe", 10),
                raw_process(2_002, Some(ROOT), "pwsh.exe", 10),
                raw_process(2_003, Some(2_002), "python.exe", 11),
            ],
        );
        let expected = if CONSOLE_HOSTS.is_empty() {
            vec![
                (GapCause::LeftJob, Some(2_001)),
                (GapCause::LeftJob, Some(2_002)),
            ]
        } else {
            vec![(GapCause::LeftJob, Some(2_002))]
        };
        assert_eq!(causes(&gaps(&table, &[lease()], true)), expected);
    }

    #[test]
    fn test_fill_gaps_flags_launchers_in_the_session() {
        let table = table(true, Vec::new());
        let mut sessions = vec![SessionUsage {
            processes: vec![ProcessUsage {
                pid: 2_005,
                name: "wsl.exe".into(),
                exe: None,
                usage: ResourceUsage::default(),
            }],
            ..session_usage(SESSION, 1.0)
        }];
        fill_gaps(&mut sessions, &[lease()], &table, NOW_MS, true);
        assert_eq!(
            causes(&sessions[0].gaps),
            [(GapCause::Launcher, Some(2_005))]
        );
    }

    #[test]
    fn test_fill_gaps_none_without_a_running_command() {
        let unbound = active_lease(1, SESSION, profile(4.0, 1_024));
        let holder = holder(SESSION);
        let table = ProcessTable::new(&[raw_process(holder.pid, None, "claude.exe", 1)]);
        assert!(gaps(&table, &[unbound], true).is_empty());

        // The root exited long enough ago that no other process can replace it.
        let mut sessions = vec![session_usage(SESSION, 1.0)];
        fill_gaps(&mut sessions, &[lease()], &table, 60_000, true);
        assert!(sessions[0].gaps.is_empty());
    }

    #[test]
    fn test_is_launcher_ignores_case_and_exe() {
        assert!(is_launcher("WSL.EXE"));
        assert!(is_launcher("systemd-run"));
        assert!(!is_launcher("wslhost.exe"));
        assert!(!is_launcher("cargo"));
    }
}
