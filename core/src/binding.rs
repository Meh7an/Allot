//! Finding the process tree a reported command runs as.
//!
//! Claude Code runs every Bash and PowerShell command in its own direct child of the
//! session's `claude.exe`: Git's `bash.exe` launcher, or `cmd.exe` running `pwsh.exe`. Hooks
//! start short-lived children in the same second, and start times are whole seconds, so the
//! earliest new child may be a hook. It exits within a moment, and the next sample then binds
//! the next earliest child.
//!
//! That child is either started for the command, after its report, or started ahead of the
//! call, before the report, to wait for it. A shell that only waits starts nothing, so no shell
//! is taken as a root before its [first work](crate::work): a shell older than the report is the
//! command's when that work started after the report, and a newer one once it has any.
//!
//! A lease keeps a binding per reported tool call. A binding takes no child another binding
//! claims: the roots of other bindings, for another lease's report that came later the children
//! that may have started after it, and a child another lease's still rootless report could
//! also have started. Where a waiting shell is among the children left, the binding takes one
//! only if the lease has as many rootless reports as there are children, so none of them can be
//! another call's. Calls of one lease may swap roots, which keeps both under that lease.
//!
//! `allot guard` reports its own process as the root of the command it starts, so a guard
//! binding has its root from the start, keeps it, and ends with it.

use allot_shared::{
    platform::{ALLOT_BINARIES, CONSOLE_HOSTS},
    types::{BoundProcess, Holder, Lease, LeaseBinding, LeaseState},
};

use crate::{
    ancestry::ProcessNode,
    classifier::{SHELLS, program_name},
    process::ProcessTable,
    work,
};

/// How long after the report a new child of the holder may still be the command's root.
/// Later children are other commands the session ran while it held the lease.
pub const REBIND_WINDOW_MS: i64 = 10_000;

/// How much later than an exited root another child may start and still replace it. Hooks and
/// the helpers Claude Code starts beside a command end within moments, and the command starts as
/// they end; a child that started later follows a command that already ran to its end.
pub const REPLACE_WINDOW_MS: i64 = 5_000;

/// How much earlier than the report a child may appear to start: start times are whole
/// seconds, rounded down. Linux adds them to the boot time, which it also rounds down to a
/// second, so there they may read up to two seconds early.
pub const START_TOLERANCE_MS: i64 = if cfg!(target_os = "linux") {
    2_000
} else {
    1_000
};

/// How long a shell may wait for its command: Claude Code gives up on one after a minute.
pub const WAITING_SHELL_MS: i64 = 60_000;

/// How long after the report a call that was not reported as ended may still hand its command
/// to a waiting shell, as after a long permission prompt. A denied or cancelled call reports no
/// end, so the wait has to end by itself.
pub const OPEN_CALL_MS: i64 = 600_000;

/// Where a lease's command stands after looking at one process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BindOutcome {
    /// The command's root process; store it when it differs from the binding's.
    Bound(BoundProcess),
    /// No root yet, but one may still start.
    Pending,
    /// No root is running and none can start any more: the command has ended, or it ended
    /// before a sample saw it.
    Ended,
}

/// What the other bindings of the active leases claim, which a binding never takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Claims {
    /// The roots of the other bindings.
    pub taken: Vec<BoundProcess>,
    /// The earliest tool call another lease of the same session reported after this binding.
    /// A child that may have started after it belongs to that call or a later one.
    pub next_report_ms: Option<i64>,
    /// The reports of other leases of the same session whose calls have not ended.
    pub rivals: Vec<Rival>,
    /// How many reports of the binding's own lease, itself included, have no root and have not
    /// ended.
    pub own_reports: usize,
}

/// A report of another lease, which may have started a child while it has no running root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rival {
    /// When the report came, in milliseconds since the Unix epoch.
    pub bound_at_ms: i64,
    /// The root found for it, which may have exited.
    pub root: Option<BoundProcess>,
}

impl Claims {
    /// The claims on `binding`, one of `lease`'s, from the other bindings of the active
    /// `leases`.
    pub fn of(leases: &[Lease], lease: &Lease, binding: &LeaseBinding) -> Self {
        let mut claims = Self::default();
        for other in leases
            .iter()
            .filter(|other| other.state == LeaseState::Active)
        {
            let same_session = other.holder.session == lease.holder.session;
            for bound in &other.bindings {
                let open = !bound.guard && !bound.ended;
                if other.id == lease.id && open && bound.root.is_none() {
                    claims.own_reports += 1;
                }
                if other.id == lease.id && bound.tool_use_id == binding.tool_use_id {
                    continue;
                }
                claims.taken.extend(bound.root);
                let rival = other.id != lease.id && same_session;
                if rival && open {
                    claims.rivals.push(Rival {
                        bound_at_ms: bound.bound_at_ms,
                        root: bound.root,
                    });
                }
                // A guard starts no child of the holder, so its report claims none.
                if rival && !bound.guard && bound.bound_at_ms > binding.bound_at_ms {
                    claims.next_report_ms = Some(
                        claims
                            .next_report_ms
                            .map_or(bound.bound_at_ms, |next| next.min(bound.bound_at_ms)),
                    );
                }
            }
        }
        claims
    }

    fn takes(&self, node: &ProcessNode) -> bool {
        self.taken
            .iter()
            .any(|root| root.pid == node.pid && root.start_time == node.start_time)
    }

    fn allows(&self, node: &ProcessNode) -> bool {
        !self.takes(node)
            && self
                .next_report_ms
                .is_none_or(|next| started_before(node, next))
    }
}

/// Finds the root of the command `binding` reports, run by `holder`, at `now_ms`, skipping
/// what `claims` names.
///
/// A guard binding keeps its root while it runs, waits while `table` predates the report, and
/// has ended otherwise.
///
/// The current root is kept while it runs. It has ended once the call was reported as ended, or
/// when it was a shell that waited for the command and has exited.
///
/// Otherwise the root is a running direct child of the holder that is not an `allot` binary or
/// a console host, is allowed by `claims`, and has started work. It either started within
/// [`REBIND_WINDOW_MS`] of the report, allowing [`START_TOLERANCE_MS`] before it, or is a shell
/// that started at most [`WAITING_SHELL_MS`] before the report and first worked after it. A
/// child replacing an exited root must have started within [`REPLACE_WINDOW_MS`] of it.
///
/// Without one the binding is pending for [`REBIND_WINDOW_MS`], and up to [`OPEN_CALL_MS`]
/// while a waiting shell could still take the command.
pub fn resolve(
    binding: &LeaseBinding,
    holder: &Holder,
    table: &ProcessTable,
    now_ms: i64,
    claims: &Claims,
) -> BindOutcome {
    if let Some(root) = binding.root
        && table.is_running(root.pid, root.start_time)
    {
        return BindOutcome::Bound(root);
    }
    if binding.guard {
        return if table.covers(binding.bound_at_ms) {
            BindOutcome::Ended
        } else {
            BindOutcome::Pending
        };
    }
    let waited = binding
        .root
        .is_some_and(|root| predates(root.start_time, binding.bound_at_ms));
    if binding.ended || waited {
        return BindOutcome::Ended;
    }
    let found = if table.is_running(holder.pid, holder.pid_start_time) {
        Candidates::of(binding, holder, table, now_ms, claims)
    } else {
        Candidates::default()
    };
    if let Some(node) = found.choose(claims.own_reports) {
        return BindOutcome::Bound(BoundProcess {
            pid: node.pid,
            start_time: node.start_time,
        });
    }
    let within = |window_ms: i64| now_ms <= binding.bound_at_ms.saturating_add(window_ms);
    if within(REBIND_WINDOW_MS) || (found.open && within(OPEN_CALL_MS)) {
        BindOutcome::Pending
    } else {
        BindOutcome::Ended
    }
}

/// The children of a holder that may run one binding's command.
#[derive(Debug, Default)]
struct Candidates<'a> {
    /// Started for the command, after its report.
    fresh: Vec<&'a ProcessNode>,
    /// Shells that waited: older than the report, first at work after it.
    waited: Vec<&'a ProcessNode>,
    /// Whether a waiting shell could still take the command, now or later.
    open: bool,
}

impl<'a> Candidates<'a> {
    fn of(
        binding: &LeaseBinding,
        holder: &Holder,
        table: &'a ProcessTable,
        now_ms: i64,
        claims: &Claims,
    ) -> Self {
        let report_ms = binding.bound_at_ms;
        let replaces_by = binding
            .root
            .map(|root| seconds_to_ms(root.start_time).saturating_add(REPLACE_WINDOW_MS));
        let rivals: Vec<i64> = claims
            .rivals
            .iter()
            .filter(|rival| now_ms <= rival.bound_at_ms.saturating_add(OPEN_CALL_MS))
            .filter(|rival| {
                rival
                    .root
                    .is_none_or(|root| !table.is_running(root.pid, root.start_time))
            })
            .map(|rival| rival.bound_at_ms)
            .collect();

        let mut found = Self::default();
        for node in table
            .children(holder.pid)
            .filter(|node| !is_excluded(&node.name) && claims.allows(node))
        {
            let older = started_before(node, report_ms);
            let worked = work::started_at(table, node);
            if older && !may_have_waited(node, report_ms) {
                continue;
            }
            let Some(worked) = worked else {
                found.open |= older;
                continue;
            };
            let in_window = if older {
                !predates(worked, report_ms)
            } else {
                start_ms(node) <= report_ms.saturating_add(REBIND_WINDOW_MS)
                    && replaces_by.is_none_or(|limit| start_ms(node) <= limit)
            };
            if !in_window {
                continue;
            }
            // A child started after this report is not an earlier report's: that one leaves it.
            let rivalled = rivals.iter().any(|&rival_ms| {
                (older || rival_ms >= report_ms) && could_run(node, worked, rival_ms)
            });
            if rivalled {
                found.open = true;
            } else if older {
                found.waited.push(node);
                found.open = true;
            } else {
                found.fresh.push(node);
            }
        }
        found
    }

    /// The child to take as the root, the earliest of those left. With a shell that waited
    /// among them, only when the lease's `own_reports` could have started every one.
    fn choose(&self, own_reports: usize) -> Option<&'a ProcessNode> {
        if !self.waited.is_empty() && self.fresh.len() + self.waited.len() > own_reports.max(1) {
            return None;
        }
        self.waited
            .iter()
            .chain(&self.fresh)
            .copied()
            .min_by_key(|node| (node.start_time, node.pid))
    }
}

/// Whether a command reported at `report_ms` could run in `node`, whose work started at
/// `worked`.
fn could_run(node: &ProcessNode, worked: u64, report_ms: i64) -> bool {
    start_ms(node) <= report_ms.saturating_add(REBIND_WINDOW_MS)
        && !predates(worked, report_ms)
        && (!started_before(node, report_ms) || may_have_waited(node, report_ms))
}

/// Whether `node`, older than a report at `report_ms`, is a shell that may have waited for it.
pub(crate) fn may_have_waited(node: &ProcessNode, report_ms: i64) -> bool {
    work::is_shell(node) && !started_before(node, report_ms.saturating_sub(WAITING_SHELL_MS))
}

/// Whether a command bound to `lease`, one of `leases`, runs or may still start at `now_ms`.
///
/// A binding still pending after [`REBIND_WINDOW_MS`] does not count: it waits for a shell that
/// may never be handed the command, and [`waiting_shell_may_run`] sees one that was.
///
/// Of an automatic lease only a root that runs counts: [`crate::automatic`] finds it.
pub fn command_may_run(lease: &Lease, leases: &[Lease], table: &ProcessTable, now_ms: i64) -> bool {
    if lease.automatic.is_some() {
        return root_runs(lease, table);
    }
    lease.bindings.iter().any(|binding| {
        let claims = Claims::of(leases, lease, binding);
        match resolve(binding, &lease.holder, table, now_ms, &claims) {
            BindOutcome::Bound(_) => true,
            BindOutcome::Pending => {
                binding.guard || now_ms <= binding.bound_at_ms.saturating_add(REBIND_WINDOW_MS)
            }
            BindOutcome::Ended => false,
        }
    })
}

/// Whether a command bound to `lease`, one of `leases`, has a running root at `now_ms`; one
/// that may still start does not count.
pub fn command_runs(lease: &Lease, leases: &[Lease], table: &ProcessTable, now_ms: i64) -> bool {
    if lease.automatic.is_some() {
        return root_runs(lease, table);
    }
    lease.bindings.iter().any(|binding| {
        let claims = Claims::of(leases, lease, binding);
        matches!(
            resolve(binding, &lease.holder, table, now_ms, &claims),
            BindOutcome::Bound(_)
        )
    })
}

/// Whether a process bound to `lease` runs, without looking for one.
fn root_runs(lease: &Lease, table: &ProcessTable) -> bool {
    lease
        .bindings
        .iter()
        .filter_map(|binding| binding.root)
        .any(|root| table.is_running(root.pid, root.start_time))
}

/// Whether a shell of `lease`'s holder that [`resolve`] cannot tie to a report may be running
/// a command of the lease, one of `leases`.
///
/// [`resolve`] takes no waiting shell it cannot tell apart from another call's, though the
/// lease's command may run in one of them. Reports of ended calls do not count.
///
/// A shell counts while it started at most [`WAITING_SHELL_MS`] before the grant, no other
/// binding claims it, and a process under it started since the grant and later than the shell:
/// a shell that only waits starts its processes at once.
pub fn waiting_shell_may_run(lease: &Lease, leases: &[Lease], table: &ProcessTable) -> bool {
    let Some(granted_at_ms) = lease.granted_at_ms else {
        return false;
    };
    let Some(report) = lease
        .bindings
        .iter()
        .rfind(|binding| !binding.guard && !binding.ended)
    else {
        return false;
    };
    if !table.is_running(lease.holder.pid, lease.holder.pid_start_time) {
        return false;
    }
    let claims = Claims::of(leases, lease, report);
    let earliest_ms = granted_at_ms.saturating_sub(WAITING_SHELL_MS);
    table.children(lease.holder.pid).any(|shell| {
        SHELLS.contains(&program_name(&shell.name).as_str())
            && !started_before(shell, earliest_ms)
            && !claims.takes(shell)
            && descendants(table, shell.pid).any(|node| {
                !is_excluded(&node.name)
                    && node.start_time > shell.start_time
                    && !started_before(node, granted_at_ms)
            })
    })
}

/// The busiest descendant of `holder` by `load`, for showing what a lease with no bound root
/// is doing. Never a kill target: nothing ties it to the lease's command.
///
/// `allot` binaries and console hosts are skipped, and processes with no load are never picked.
pub fn busiest_descendant<'a, F>(
    holder: &Holder,
    table: &'a ProcessTable,
    load: F,
) -> Option<&'a ProcessNode>
where
    F: Fn(&ProcessNode) -> f32,
{
    if !table.is_running(holder.pid, holder.pid_start_time) {
        return None;
    }
    let mut busiest: Option<(&ProcessNode, f32)> = None;
    for node in descendants(table, holder.pid) {
        if is_excluded(&node.name) {
            continue;
        }
        let node_load = load(node);
        if node_load > 0.0 && busiest.is_none_or(|(_, best)| node_load > best) {
            busiest = Some((node, node_load));
        }
    }
    busiest.map(|(node, _)| node)
}

/// Every process under the process `pid`, in no particular order.
fn descendants(table: &ProcessTable, pid: u32) -> impl Iterator<Item = &ProcessNode> {
    let mut pending: Vec<&ProcessNode> = table.children(pid).collect();
    std::iter::from_fn(move || {
        let node = pending.pop()?;
        pending.extend(table.children(node.pid));
        Some(node)
    })
}

/// Whether `node` started early enough before `cutoff_ms` that it cannot belong to a command
/// reported at `cutoff_ms`.
pub fn started_before(node: &ProcessNode, cutoff_ms: i64) -> bool {
    predates(node.start_time, cutoff_ms)
}

/// [`started_before`] for a start time in seconds.
pub(crate) fn predates(start_time: u64, cutoff_ms: i64) -> bool {
    seconds_to_ms(start_time) < cutoff_ms.saturating_sub(START_TOLERANCE_MS)
}

pub(crate) fn is_excluded(name: &str) -> bool {
    CONSOLE_HOSTS
        .iter()
        .chain(&ALLOT_BINARIES)
        .any(|excluded| name.eq_ignore_ascii_case(excluded))
}

fn start_ms(node: &ProcessNode) -> i64 {
    seconds_to_ms(node.start_time)
}

pub(crate) fn seconds_to_ms(seconds: u64) -> i64 {
    i64::try_from(seconds)
        .unwrap_or(i64::MAX)
        .saturating_mul(1_000)
}

#[cfg(test)]
mod tests {
    use allot_shared::{
        platform::{CLI_EXE, DAEMON_EXE, MCP_EXE},
        types::SessionKey,
    };

    use super::*;
    use crate::{sampler::RawProcess, test_support::raw_process};

    /// The report arrives at 100.5 s; the holder is PID 10, started at 50 s.
    const REPORT_MS: i64 = 100_500;

    fn holder() -> Holder {
        Holder {
            session: SessionKey("s".into()),
            pid: 10,
            pid_start_time: 50,
        }
    }

    fn binding(root: Option<BoundProcess>) -> LeaseBinding {
        LeaseBinding {
            tool_use_id: "toolu_01".into(),
            bound_at_ms: REPORT_MS,
            root,
            guard: false,
            ended: false,
        }
    }

    fn root(pid: u32, start_time: u64) -> Option<BoundProcess> {
        Some(BoundProcess { pid, start_time })
    }

    fn bound(pid: u32, start_time: u64) -> BindOutcome {
        BindOutcome::Bound(BoundProcess { pid, start_time })
    }

    fn table(extra: &[RawProcess]) -> ProcessTable {
        let mut processes = vec![
            raw_process(1, None, "explorer.exe", 1),
            raw_process(10, Some(1), "claude.exe", 50),
            raw_process(11, Some(10), MCP_EXE, 51),
        ];
        processes.extend_from_slice(extra);
        // Every shell the holder starts here runs a program.
        processes.extend(
            extra
                .iter()
                .filter(|process| process.parent_pid == Some(10))
                .filter(|process| ["bash.exe", "cmd.exe"].contains(&process.name.as_str()))
                .map(|shell| {
                    let pid = Some(shell.pid);
                    raw_process(shell.pid + 1_000, pid, "git.exe", shell.start_time)
                }),
        );
        ProcessTable::new(&processes)
    }

    /// As [`table`], but with nothing running that `extra` does not name.
    fn bare(extra: &[RawProcess]) -> ProcessTable {
        let mut processes = vec![raw_process(10, Some(1), "claude.exe", 50)];
        processes.extend_from_slice(extra);
        ProcessTable::new(&processes)
    }

    fn resolve_in(table: &ProcessTable, now_ms: i64, claims: &Claims) -> BindOutcome {
        resolve(&binding(None), &holder(), table, now_ms, claims)
    }

    /// A shell that started at `start` and has run a program since `worked`.
    fn worked(pid: u32, start: u64, worked: u64) -> [RawProcess; 2] {
        [
            raw_process(pid, Some(10), "bash.exe", start),
            raw_process(pid + 100, Some(pid), "cargo.exe", worked),
        ]
    }

    fn resolve_at(extra: &[RawProcess], root: Option<BoundProcess>, now_ms: i64) -> BindOutcome {
        resolve(
            &binding(root),
            &holder(),
            &table(extra),
            now_ms,
            &Claims::default(),
        )
    }

    #[test]
    fn test_resolve_binds_the_earliest_new_child() {
        let extra = [
            raw_process(30, Some(10), "bash.exe", 102),
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(21, Some(20), "bash.exe", 101),
        ];
        assert_eq!(resolve_at(&extra, None, 103_000), bound(20, 101));
    }

    #[test]
    fn test_resolve_allows_the_start_tolerance_before_the_report() {
        // With a one-second tolerance, 100 s may still follow a 100.5 s report.
        let earliest = u64::try_from(REPORT_MS - START_TOLERANCE_MS)
            .unwrap()
            .div_ceil(1_000);
        let extra = [raw_process(20, Some(10), "cmd.exe", earliest)];
        assert_eq!(resolve_at(&extra, None, 101_000), bound(20, earliest));
        let extra = [raw_process(20, Some(10), "cmd.exe", earliest - 1)];
        assert_eq!(resolve_at(&extra, None, 101_000), BindOutcome::Pending);
    }

    #[test]
    fn test_resolve_skips_allot_binaries_and_console_hosts() {
        let extra: Vec<RawProcess> = [
            Some(raw_process(20, Some(10), &CLI_EXE.to_uppercase(), 101)),
            CONSOLE_HOSTS
                .first()
                .map(|host| raw_process(21, Some(10), host, 101)),
            Some(raw_process(22, Some(10), DAEMON_EXE, 101)),
            Some(raw_process(23, Some(10), "cmd.exe", 102)),
        ]
        .into_iter()
        .flatten()
        .collect();
        assert_eq!(resolve_at(&extra, None, 103_000), bound(23, 102));
    }

    #[test]
    fn test_resolve_skips_grandchildren_and_other_sessions() {
        let extra = [
            raw_process(40, Some(1), "claude.exe", 60),
            raw_process(41, Some(40), "bash.exe", 101),
            raw_process(20, Some(11), "cmd.exe", 101),
        ];
        assert_eq!(resolve_at(&extra, None, 103_000), BindOutcome::Pending);
    }

    #[test]
    fn test_resolve_keeps_a_running_root() {
        let extra = [
            raw_process(20, Some(10), "cmd.exe", 101),
            raw_process(30, Some(10), "bash.exe", 102),
        ];
        assert_eq!(resolve_at(&extra, root(30, 102), 103_000), bound(30, 102));
    }

    #[test]
    fn test_resolve_rebinds_when_a_hook_root_exits() {
        // The hook's cmd.exe (PID 20) was bound and is gone; the command's shell remains.
        let extra = [
            raw_process(30, Some(10), "cmd.exe", 101),
            raw_process(31, Some(30), "pwsh.exe", 101),
        ];
        assert_eq!(resolve_at(&extra, root(20, 101), 120_000), bound(30, 101));
    }

    #[test]
    fn test_resolve_rebinds_past_a_reused_pid() {
        // PID 20 now belongs to a process that started later than the bound root.
        let extra = [
            raw_process(20, Some(10), "git.exe", 105),
            raw_process(30, Some(10), "cmd.exe", 102),
        ];
        assert_eq!(resolve_at(&extra, root(20, 101), 106_000), bound(30, 102));
    }

    #[test]
    fn test_resolve_skips_the_root_of_another_lease() {
        // Two leases of one session reported a second apart; lease A already holds PID 20.
        let extra = [
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(30, Some(10), "bash.exe", 102),
        ];
        let claims = Claims {
            taken: vec![BoundProcess {
                pid: 20,
                start_time: 101,
            }],
            next_report_ms: None,
            ..Claims::default()
        };
        let outcome = resolve(&binding(None), &holder(), &table(&extra), 103_000, &claims);
        assert_eq!(outcome, bound(30, 102));
    }

    #[test]
    fn test_resolve_does_not_replace_a_root_with_a_later_command() {
        // The command (PID 20) ended; the session started another command six seconds after it.
        let extra = [raw_process(30, Some(10), "bash.exe", 107)];
        let ended = root(20, 101);
        assert_eq!(resolve_at(&extra, ended, 108_000), BindOutcome::Pending);
        assert_eq!(resolve_at(&extra, ended, 111_000), BindOutcome::Ended);
    }

    #[test]
    fn test_resolve_ignores_children_after_the_rebind_window() {
        let extra = [raw_process(20, Some(10), "git.exe", 111)];
        let ended = root(30, 101);
        assert_eq!(resolve_at(&extra, ended, 105_000), BindOutcome::Pending);
        assert_eq!(resolve_at(&extra, ended, 112_000), BindOutcome::Ended);
        assert_eq!(resolve_at(&extra, None, 110_500), BindOutcome::Pending);
        assert_eq!(resolve_at(&extra, None, 110_501), BindOutcome::Ended);
    }

    #[test]
    fn test_resolve_finds_nothing_under_a_dead_or_reused_holder() {
        let extra = [raw_process(20, Some(10), "cmd.exe", 101)];
        let mut reused = holder();
        reused.pid_start_time = 49;
        assert_eq!(
            resolve(
                &binding(None),
                &reused,
                &table(&extra),
                103_000,
                &Claims::default()
            ),
            BindOutcome::Pending
        );
    }

    #[test]
    fn test_busiest_descendant_picks_the_heaviest_non_allot_process() {
        let extra = [
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(21, Some(20), "cargo.exe", 101),
            raw_process(22, Some(21), "rustc.exe", 102),
            raw_process(23, Some(40), "rustc.exe", 102),
        ];
        let table = table(&extra);
        let load = |node: &ProcessNode| match node.pid {
            11 => 9.0,
            21 => 0.5,
            22 => 3.0,
            23 => 8.0,
            _ => 0.0,
        };
        let busiest = busiest_descendant(&holder(), &table, load).unwrap();
        assert_eq!(busiest.pid, 22);
    }

    #[test]
    fn test_busiest_descendant_is_none_when_idle() {
        let extra = [raw_process(20, Some(10), "bash.exe", 101)];
        assert!(busiest_descendant(&holder(), &table(&extra), |_| 0.0).is_none());
    }

    #[test]
    fn test_resolve_leaves_children_of_another_leases_later_report() {
        // Another lease of the session reported a command at 103.4 s; its shell read 103 s.
        let extra = [raw_process(30, Some(10), "bash.exe", 103)];
        let claims = Claims {
            taken: Vec::new(),
            next_report_ms: Some(103_400),
            ..Claims::default()
        };
        let outcome = resolve(&binding(None), &holder(), &table(&extra), 104_000, &claims);
        assert_eq!(outcome, BindOutcome::Pending);
        let extra = [
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(30, Some(10), "bash.exe", 103),
        ];
        let outcome = resolve(&binding(None), &holder(), &table(&extra), 104_000, &claims);
        assert_eq!(outcome, bound(20, 101));
    }

    fn reported(tool_use_id: &str, bound_at_ms: i64, root: Option<BoundProcess>) -> LeaseBinding {
        LeaseBinding {
            tool_use_id: tool_use_id.into(),
            bound_at_ms,
            root,
            guard: false,
            ended: false,
        }
    }

    /// A guard binding of `allot` PID 25, which started at 100 s, inside a command of the
    /// session.
    fn guarded() -> LeaseBinding {
        LeaseBinding::guard(
            BoundProcess {
                pid: 25,
                start_time: 100,
            },
            REPORT_MS,
        )
    }

    #[test]
    fn test_resolve_keeps_a_guard_root_while_it_runs_and_never_replaces_it() {
        let guard = raw_process(25, Some(20), CLI_EXE, 100);
        let shell = raw_process(20, Some(10), "bash.exe", 100);
        let outcome = resolve(
            &guarded(),
            &holder(),
            &table(&[shell.clone(), guard]),
            200_000,
            &Claims::default(),
        );
        assert_eq!(outcome, bound(25, 100));
        // A new child of the holder is another command, not the guarded one.
        let next = raw_process(30, Some(10), "bash.exe", 101);
        let outcome = resolve(
            &guarded(),
            &holder(),
            &table(&[shell, next]),
            102_000,
            &Claims::default(),
        );
        assert_eq!(outcome, BindOutcome::Ended);
    }

    #[test]
    fn test_resolve_waits_for_a_sample_taken_after_the_guard_reported() {
        let processes = [raw_process(10, Some(1), "claude.exe", 50)];
        let before = ProcessTable::at(&processes, REPORT_MS - 400);
        let outcome = resolve(
            &guarded(),
            &holder(),
            &before,
            REPORT_MS,
            &Claims::default(),
        );
        assert_eq!(outcome, BindOutcome::Pending);
        let after = ProcessTable::at(&processes, REPORT_MS + 5_000);
        let outcome = resolve(&guarded(), &holder(), &after, REPORT_MS, &Claims::default());
        assert_eq!(outcome, BindOutcome::Ended);
    }

    #[test]
    fn test_claims_of_take_a_guard_root_but_not_its_report() {
        let leases = [
            lease_with(1, "s", vec![reported("a", 100_000, None)]),
            lease_with(2, "s", vec![guarded()]),
        ];
        let claims = Claims::of(&leases, &leases[0], &leases[0].bindings[0]);
        assert_eq!(claims.taken, [guarded().root.unwrap()]);
        assert_eq!(claims.next_report_ms, None);
    }

    fn lease_with(id: i64, session: &str, bindings: Vec<LeaseBinding>) -> Lease {
        Lease {
            bindings,
            ..crate::test_support::active_lease(id, session, crate::test_support::profile(4.0, 0))
        }
    }

    #[test]
    fn test_claims_of_take_every_other_root_and_the_next_report_of_another_lease() {
        let leases = [
            lease_with(
                1,
                "s",
                vec![
                    reported("a", 100_000, root(20, 100)),
                    reported("b", 102_000, None),
                    reported("c", 104_000, root(40, 104)),
                ],
            ),
            lease_with(
                2,
                "s",
                vec![
                    reported("d", 101_000, root(30, 101)),
                    reported("e", 106_000, None),
                    reported("f", 103_000, None),
                ],
            ),
            lease_with(3, "other", vec![reported("g", 102_500, root(50, 102))]),
            Lease {
                state: LeaseState::Released,
                ..lease_with(4, "s", vec![reported("h", 102_100, root(60, 102))])
            },
        ];
        let claims = Claims::of(&leases, &leases[0], &leases[0].bindings[1]);
        let pids: Vec<u32> = claims.taken.iter().map(|root| root.pid).collect();
        assert_eq!(pids, [20, 40, 30, 50]);
        // Lease 1's own later report "c" may share a root with "b"; lease 3 is another session.
        assert_eq!(claims.next_report_ms, Some(103_000));
        let last = Claims::of(&leases, &leases[1], &leases[1].bindings[1]);
        assert_eq!(last.next_report_ms, None);
    }

    #[test]
    fn test_command_may_run_while_any_binding_runs_or_may_start() {
        let extra = [raw_process(20, Some(10), "bash.exe", 101)];
        let table = table(&extra);
        let mut lease = lease_with(
            1,
            "s",
            vec![
                reported("a", 90_000, root(15, 90)),
                reported("b", REPORT_MS, root(20, 101)),
            ],
        );
        lease.holder = holder();
        let now = 200_000;
        assert!(command_may_run(
            &lease,
            std::slice::from_ref(&lease),
            &table,
            now
        ));
        lease.bindings.truncate(1);
        assert!(!command_may_run(
            &lease,
            std::slice::from_ref(&lease),
            &table,
            now
        ));
        lease.bindings.clear();
        assert!(!command_may_run(
            &lease,
            std::slice::from_ref(&lease),
            &table,
            now
        ));
    }

    #[test]
    fn test_resolve_never_takes_a_shell_that_has_started_nothing() {
        // A shell waiting since before the report and one started after it, both only Git's
        // launcher and interpreter.
        let table = bare(&[
            raw_process(20, Some(10), "bash.exe", 97),
            raw_process(21, Some(20), "bash.exe", 97),
            raw_process(30, Some(10), "bash.exe", 101),
            raw_process(31, Some(30), "bash.exe", 101),
        ]);
        let claims = Claims::default();
        assert_eq!(resolve_in(&table, 103_000, &claims), BindOutcome::Pending);
        // The older one may still be handed the command after a long permission prompt.
        assert_eq!(resolve_in(&table, 300_000, &claims), BindOutcome::Pending);
        assert_eq!(resolve_in(&table, 800_000, &claims), BindOutcome::Ended);
    }

    #[test]
    fn test_resolve_takes_a_waiting_shell_once_it_works() {
        let claims = Claims::default();
        let table = bare(&worked(20, 97, 104));
        assert_eq!(resolve_in(&table, 300_000, &claims), bound(20, 97));
        // The next call's shell, started after the report, waits and is left alone.
        let mut processes = worked(20, 97, 104).to_vec();
        processes.push(raw_process(30, Some(10), "bash.exe", 102));
        let table = bare(&processes);
        assert_eq!(resolve_in(&table, 105_000, &claims), bound(20, 97));
    }

    #[test]
    fn test_resolve_leaves_an_older_shell_that_worked_before_the_report() {
        // A background command (PID 20) that was at work already, and a shell too old to wait.
        let claims = Claims::default();
        let table_of_busy = bare(&worked(20, 97, 98));
        assert_eq!(
            resolve_in(&table_of_busy, 111_000, &claims),
            BindOutcome::Ended
        );
        let table_of_old = bare(&worked(20, 30, 104));
        assert_eq!(
            resolve_in(&table_of_old, 111_000, &claims),
            BindOutcome::Ended
        );
    }

    #[test]
    fn test_resolve_takes_one_of_two_working_shells_only_for_two_reports() {
        let mut processes = worked(20, 97, 104).to_vec();
        processes.extend(worked(30, 98, 105));
        let table = bare(&processes);
        let one = Claims {
            own_reports: 1,
            ..Claims::default()
        };
        assert_eq!(resolve_in(&table, 106_000, &one), BindOutcome::Pending);
        let two = Claims {
            own_reports: 2,
            ..Claims::default()
        };
        assert_eq!(resolve_in(&table, 106_000, &two), bound(20, 97));
    }

    #[test]
    fn test_resolve_leaves_a_shell_another_leases_open_report_may_have_started() {
        let table = bare(&worked(20, 99, 104));
        let rival = |bound_at_ms| Claims {
            rivals: vec![Rival {
                bound_at_ms,
                root: None,
            }],
            ..Claims::default()
        };
        // Reported before the shell worked: the command may be that call's.
        assert_eq!(
            resolve_in(&table, 105_000, &rival(102_000)),
            BindOutcome::Pending
        );
        // Reported after it worked: it cannot be.
        assert_eq!(resolve_in(&table, 109_000, &rival(108_000)), bound(20, 99));
    }

    #[test]
    fn test_resolve_ends_a_reported_call_and_a_waited_shell_that_exited() {
        let table = bare(&worked(30, 98, 105));
        let ended = LeaseBinding {
            ended: true,
            ..binding(None)
        };
        let claims = Claims::default();
        let outcome = resolve(&ended, &holder(), &table, 106_000, &claims);
        assert_eq!(outcome, BindOutcome::Ended);
        // The shell it waited in (PID 20) is gone; the other shell is a later call's.
        let outcome = resolve(&binding(root(20, 97)), &holder(), &table, 106_000, &claims);
        assert_eq!(outcome, BindOutcome::Ended);
    }

    #[test]
    fn test_command_may_run_does_not_wait_on_an_unused_waiting_shell() {
        let table = bare(&[raw_process(20, Some(10), "bash.exe", 97)]);
        let mut lease = lease_with(1, "s", vec![reported("a", REPORT_MS, None)]);
        lease.holder = holder();
        let leases = std::slice::from_ref(&lease);
        assert!(command_may_run(&lease, leases, &table, 105_000));
        assert!(!command_may_run(&lease, leases, &table, 200_000));
    }
}
