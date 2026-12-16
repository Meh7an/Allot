//! Planning a kill: exactly the process tree bound to a lease, never anything that runs the
//! session or the coordinator.
//!
//! The plan is terminated top-down, root first: a shell killed after its child would run its
//! next statement in between. On Windows a killed parent's children keep its PID as their
//! parent PID, so later sweeps still find processes a dying parent started at the last moment.
//! Unix re-parents them instead, so a Unix kill also follows the sessions the tree leads.
//!
//! A command run through `allot guard` is the tree below the guard process. The guard itself
//! is an `allot` binary and keeps running: it ends once its command ends, and passes on how.

use std::collections::{HashMap, HashSet};

use allot_shared::{
    platform::{ALLOT_BINARIES, SESSION_ROOTS},
    types::{Holder, Lease, LeaseBinding, LeaseState},
};

use crate::{
    ancestry::{ProcessNode, ancestry},
    binding::{may_have_waited, started_before},
    process::ProcessTable,
};

/// A process identified across PID reuse.
type ProcessKey = (u32, u64);

/// Session IDs by PID, as Unix reports them: a session's ID is the PID of the process that
/// started it with `setsid`.
pub type Sessions = HashMap<u32, u32>;

/// One process a kill terminates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillTarget {
    /// Process ID.
    pub pid: u32,
    /// Start time in seconds since the Unix epoch; a process with the same PID and another
    /// start time is not this one.
    pub start_time: u64,
    /// Executable name.
    pub name: String,
    /// Levels below the bound root, which is 0; below a guard, its children are 0.
    pub depth: u32,
}

/// A process inside the bound tree that a kill leaves running, together with everything
/// below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spared {
    /// Process ID.
    pub pid: u32,
    /// Executable name.
    pub name: String,
    /// Why it was left running.
    pub reason: SpareReason,
}

/// Why a kill left a process running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpareReason {
    /// A lease holder, one of its ancestors, the daemon or its ancestors, or an `allot` binary.
    Protected,
    /// It started before the command was reported, so it is not part of the command.
    OlderThanReport,
}

/// Why a kill was refused before anything was terminated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KillRefusal {
    /// The lease has no bound root, so nothing ties it to a process tree.
    #[error("the lease has no bound process tree")]
    NotBound,
    /// The bound root is not running any more (or its PID now belongs to another process).
    #[error("the bound process {pid} is no longer running")]
    RootGone {
        /// The bound root's PID.
        pid: u32,
    },
    /// The bound root is a protected process.
    #[error("the bound process {pid} ({name}) is protected")]
    RootProtected {
        /// The bound root's PID.
        pid: u32,
        /// Its executable name.
        name: String,
    },
    /// The bound root started before the command was reported.
    #[error("the bound process {pid} ({name}) started before the command was reported")]
    RootOlderThanReport {
        /// The bound root's PID.
        pid: u32,
        /// Its executable name.
        name: String,
    },
}

/// What a kill did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KillReport {
    /// Processes terminated, in the order they were terminated.
    pub terminated: Vec<KillTarget>,
    /// Processes that could not be terminated, with the last error for each.
    pub failed: Vec<KillFailure>,
    /// Processes in the tree left running on purpose.
    pub spared: Vec<Spared>,
    /// Sweeps that found something to terminate.
    pub sweeps: u32,
}

impl KillReport {
    /// Adds what another kill of the same lease did.
    pub fn absorb(&mut self, other: Self) {
        self.terminated.extend(other.terminated);
        self.failed.extend(other.failed);
        self.spared.extend(other.spared);
        self.sweeps = self.sweeps.max(other.sweeps);
    }
}

/// A process a kill could not terminate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillFailure {
    /// The process.
    pub target: KillTarget,
    /// What the OS said.
    pub error: String,
}

/// Whether a process named `name` is never killed, wherever it runs: an `allot` binary, or a
/// Claude Code session, such as a nested `claude -p` a command started without the allot MCP
/// server. The tree kill and the Linux scope kill both ask this, so they spare the same
/// processes.
pub fn is_protected_name(name: &str) -> bool {
    ALLOT_BINARIES
        .iter()
        .chain(SESSION_ROOTS)
        .any(|protected| name.eq_ignore_ascii_case(protected))
}

/// Processes no kill may terminate: the lease's holder and its ancestors (the terminal or
/// editor it runs in), every other running lease holder, the daemon and its ancestors, and
/// anything named like an `allot` binary or a Claude Code session ([`is_protected_name`]).
///
/// Other holders' ancestors are not protected: a command that starts a nested Claude session
/// is that session's ancestor, and only the nested session itself must survive the kill.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Protected {
    processes: HashSet<ProcessKey>,
}

impl Protected {
    /// Protects `holder` and the daemon `own_pid` with their ancestors as `table` shows them,
    /// and every running process among `others`.
    pub fn new<'a, I>(table: &ProcessTable, holder: &Holder, others: I, own_pid: u32) -> Self
    where
        I: IntoIterator<Item = &'a Holder>,
    {
        let lineage = |pid| ancestry(pid, |pid| table.get(pid).cloned());
        let mut processes: HashSet<ProcessKey> = others
            .into_iter()
            .filter(|other| table.is_running(other.pid, other.pid_start_time))
            .map(|other| (other.pid, other.pid_start_time))
            .collect();
        if table.is_running(holder.pid, holder.pid_start_time) {
            processes.extend(lineage(holder.pid).iter().map(key));
        }
        processes.extend(lineage(own_pid).iter().map(key));
        Self { processes }
    }

    /// Whether `node` must never be terminated.
    pub fn covers(&self, node: &ProcessNode) -> bool {
        self.processes.contains(&key(node)) || is_protected_name(&node.name)
    }
}

/// The processes a kill of one lease terminates, grown on every sweep by the processes that
/// appeared below them since.
#[derive(Debug, Clone)]
pub struct KillPlan {
    bound_at_ms: i64,
    protected: Protected,
    /// The guard whose children the plan takes, though it keeps running itself.
    guard: Option<ProcessKey>,
    /// Every process planned so far: parents before children within one growth step.
    planned: Vec<KillTarget>,
    spared: Vec<Spared>,
    /// The spared processes, which keep everything below them out of the plan.
    spared_keys: HashSet<ProcessKey>,
    /// Planned processes seen leading their own session, with their depth.
    session_leaders: HashMap<ProcessKey, u32>,
}

impl KillPlan {
    /// Plans the kill of the tree under `binding`'s root, as `table` shows it; for a guard
    /// binding, of the trees below the guard, including children it starts later.
    ///
    /// Protected processes and processes older than the report are left running with
    /// everything below them. A root that is a shell which waited for the command is planned
    /// all the same, and then only what is older than that shell counts as old.
    ///
    /// # Errors
    ///
    /// A [`KillRefusal`] when the binding has no root, the root is not running, is protected,
    /// or started before the report without being a shell that may have waited for it. A guard
    /// root is neither checked for protection nor age.
    pub fn new(
        binding: &LeaseBinding,
        table: &ProcessTable,
        protected: Protected,
    ) -> Result<Self, KillRefusal> {
        let root = binding.root.ok_or(KillRefusal::NotBound)?;
        let node = table
            .get(root.pid)
            .filter(|node| node.start_time == root.start_time)
            .ok_or(KillRefusal::RootGone { pid: root.pid })?;
        if binding.guard {
            let mut plan = Self::with_tops(binding.bound_at_ms, protected, Vec::new());
            plan.guard = Some(key(node));
            plan.grow(table);
            return Ok(plan);
        }
        if protected.covers(node) {
            return Err(KillRefusal::RootProtected {
                pid: node.pid,
                name: node.name.clone(),
            });
        }
        let older = started_before(node, binding.bound_at_ms);
        if older && !may_have_waited(node, binding.bound_at_ms) {
            return Err(KillRefusal::RootOlderThanReport {
                pid: node.pid,
                name: node.name.clone(),
            });
        }
        // Everything under a shell that waited is the command's, its interpreter included.
        let cutoff_ms = if older {
            i64::try_from(node.start_time)
                .unwrap_or(i64::MAX)
                .saturating_mul(1_000)
        } else {
            binding.bound_at_ms
        };
        let mut plan = Self::with_tops(cutoff_ms, protected, vec![target(node, 0)]);
        plan.grow(table);
        Ok(plan)
    }

    fn with_tops(bound_at_ms: i64, protected: Protected, planned: Vec<KillTarget>) -> Self {
        Self {
            bound_at_ms,
            protected,
            guard: None,
            planned,
            spared: Vec::new(),
            spared_keys: HashSet::new(),
            session_leaders: HashMap::new(),
        }
    }

    /// Plans the kill of what `lease`'s commands moved out of the process tree (Windows): the
    /// members of its holder's strict job that the holder's tree no longer reaches, started
    /// after the lease's first report, and everything below them. A member that started while
    /// a command of another lease of the session ran may be that lease's, so it is left alone.
    /// `None` when there is no such process.
    pub fn detached(
        lease: &Lease,
        leases: &[Lease],
        table: &ProcessTable,
        protected: Protected,
    ) -> Option<Self> {
        let holder = &lease.holder;
        let job = (holder.pid, holder.pid_start_time);
        let first_report_ms = lease
            .bindings
            .iter()
            .map(|binding| binding.bound_at_ms)
            .min()?;
        let others: Vec<&LeaseBinding> = leases
            .iter()
            .filter(|other| {
                other.id != lease.id
                    && other.state == LeaseState::Active
                    && other.holder.session == holder.session
            })
            .flat_map(|other| &other.bindings)
            .filter(|binding| {
                binding
                    .root
                    .is_some_and(|root| table.is_running(root.pid, root.start_time))
            })
            .collect();
        let reaches_holder = |node: &ProcessNode| {
            ancestry(node.pid, |pid| table.get(pid).cloned())
                .iter()
                .any(|ancestor| key(ancestor) == job)
        };
        let candidates: HashSet<ProcessKey> = table
            .iter()
            .filter(|node| table.job_of(node.pid) == Some(job))
            .filter(|node| !started_before(node, first_report_ms) && !protected.covers(node))
            .filter(|node| {
                others
                    .iter()
                    .all(|other| started_before(node, other.bound_at_ms))
            })
            .filter(|node| !reaches_holder(node))
            .map(key)
            .collect();
        // The topmost candidates; growing the plan adds the rest below them.
        let mut tops: Vec<&ProcessNode> = table
            .iter()
            .filter(|node| candidates.contains(&key(node)))
            .filter(|node| {
                !node
                    .parent_pid
                    .and_then(|pid| table.get(pid))
                    .filter(|parent| parent.start_time <= node.start_time)
                    .is_some_and(|parent| candidates.contains(&key(parent)))
            })
            .collect();
        if tops.is_empty() {
            return None;
        }
        tops.sort_by_key(|node| (node.start_time, node.pid));
        let tops = tops.into_iter().map(|node| target(node, 0)).collect();
        let mut plan = Self::with_tops(first_report_ms, protected, tops);
        plan.grow(table);
        Some(plan)
    }

    /// Every process planned so far.
    pub fn planned(&self) -> &[KillTarget] {
        &self.planned
    }

    /// Processes in the tree left running on purpose.
    pub fn spared(&self) -> &[Spared] {
        &self.spared
    }

    /// The processes one sweep terminates, root first: every planned process still running
    /// in `table`, after adding the processes that appeared below planned ones.
    pub fn sweep(&mut self, table: &ProcessTable) -> Vec<KillTarget> {
        self.grow(table);
        let mut targets: Vec<KillTarget> = self
            .planned
            .iter()
            .filter(|target| table.is_running(target.pid, target.start_time))
            .cloned()
            .collect();
        targets.sort_by_key(|target| target.depth);
        targets
    }

    /// [`Self::sweep`] for Unix, where `sessions` holds the session ID of every process in
    /// `table`. Also plans every member of a session that a planned process leads, wherever
    /// it was re-parented to, and everything below it.
    ///
    /// A session ID stays taken while any member runs, so the members of a planned leader's
    /// session belong to the command even after the leader exited. Members below a spared
    /// process are left running with it; protected members and members older than the
    /// report are spared as in the tree.
    pub fn sweep_sessions(&mut self, table: &ProcessTable, sessions: &Sessions) -> Vec<KillTarget> {
        loop {
            self.grow(table);
            if !self.adopt_session_members(table, sessions) {
                break;
            }
        }
        self.sweep(table)
    }

    /// Plans the members of planned leaders' sessions that are neither planned nor spared
    /// yet, and returns whether any was planned.
    fn adopt_session_members(&mut self, table: &ProcessTable, sessions: &Sessions) -> bool {
        for target in &self.planned {
            if sessions.get(&target.pid) == Some(&target.pid)
                && table.is_running(target.pid, target.start_time)
            {
                self.session_leaders
                    .entry((target.pid, target.start_time))
                    .or_insert(target.depth);
            }
        }
        // A leader's PID that now runs another process was freed, so its session is over.
        let leaders: HashMap<u32, u32> = self
            .session_leaders
            .iter()
            .filter(|&(&(pid, start_time), _)| {
                table
                    .get(pid)
                    .is_none_or(|node| node.start_time == start_time)
            })
            .map(|(&(pid, _), &depth)| (pid, depth))
            .collect();
        let seen: HashSet<ProcessKey> = self
            .planned
            .iter()
            .map(|target| (target.pid, target.start_time))
            .chain(self.spared_keys.iter().copied())
            .collect();
        let mut members: Vec<(&ProcessNode, u32)> = table
            .iter()
            .filter(|node| !seen.contains(&key(node)))
            .filter_map(|node| {
                let depth = leaders.get(sessions.get(&node.pid)?)?;
                Some((node, depth + 1))
            })
            .collect();
        members.sort_by_key(|(node, _)| (node.start_time, node.pid));

        let mut adopted: HashSet<ProcessKey> = HashSet::new();
        for (node, depth) in members {
            // Below a planned process the next growth step plans it at its real depth; below a
            // spared one it is left running with that process.
            let below_seen = ancestry(node.pid, |pid| table.get(pid).cloned())
                .iter()
                .skip(1)
                .map(key)
                .any(|ancestor| seen.contains(&ancestor) || adopted.contains(&ancestor));
            if below_seen {
                continue;
            }
            if self.protected.covers(node) {
                self.spare(node, SpareReason::Protected);
            } else if started_before(node, self.bound_at_ms) {
                self.spare(node, SpareReason::OlderThanReport);
            } else {
                adopted.insert(key(node));
                self.planned.push(target(node, depth));
            }
        }
        !adopted.is_empty()
    }

    /// Adds every unplanned descendant of a planned process, and every new child of the guard,
    /// skipping protected and old ones with everything below them.
    fn grow(&mut self, table: &ProcessTable) {
        let mut seen: HashSet<ProcessKey> = self
            .planned
            .iter()
            .map(|target| (target.pid, target.start_time))
            .chain(self.spared_keys.iter().copied())
            .collect();
        if let Some((pid, start_time)) = self.guard {
            self.place_children(table.children_of(pid, start_time), 0, &mut seen);
        }
        let mut next = 0;
        while next < self.planned.len() {
            let parent = &self.planned[next];
            let (pid, start_time, depth) = (parent.pid, parent.start_time, parent.depth + 1);
            self.place_children(table.children_of(pid, start_time), depth, &mut seen);
            next += 1;
        }
    }

    /// Plans the `children` not `seen` yet at `depth`, earliest first, or spares them.
    fn place_children<'a>(
        &mut self,
        children: impl Iterator<Item = &'a ProcessNode>,
        depth: u32,
        seen: &mut HashSet<ProcessKey>,
    ) {
        let mut children: Vec<&ProcessNode> =
            children.filter(|child| seen.insert(key(child))).collect();
        children.sort_by_key(|child| (child.start_time, child.pid));
        for child in children {
            let reason = if self.protected.covers(child) {
                Some(SpareReason::Protected)
            } else if started_before(child, self.bound_at_ms) {
                Some(SpareReason::OlderThanReport)
            } else {
                None
            };
            match reason {
                Some(reason) => self.spare(child, reason),
                None => self.planned.push(target(child, depth)),
            }
        }
    }

    fn spare(&mut self, node: &ProcessNode, reason: SpareReason) {
        self.spared_keys.insert(key(node));
        if !self.spared.iter().any(|spared| spared.pid == node.pid) {
            self.spared.push(Spared {
                pid: node.pid,
                name: node.name.clone(),
                reason,
            });
        }
    }
}

fn key(node: &ProcessNode) -> ProcessKey {
    (node.pid, node.start_time)
}

fn target(node: &ProcessNode, depth: u32) -> KillTarget {
    KillTarget {
        pid: node.pid,
        start_time: node.start_time,
        name: node.name.clone(),
        depth,
    }
}

#[cfg(test)]
mod tests {
    use allot_shared::{
        platform::CLI_EXE,
        types::{BoundProcess, SessionKey},
    };

    use super::*;
    use crate::{
        sampler::RawProcess,
        test_support::{active_lease, profile, raw_process},
    };

    /// The command was reported at 100.5 s.
    const REPORT_MS: i64 = 100_500;
    /// The daemon's PID.
    const ALLOTD: u32 = 5;

    fn holder(pid: u32, pid_start_time: u64) -> Holder {
        Holder {
            session: SessionKey(format!("s{pid}")),
            pid,
            pid_start_time,
        }
    }

    fn binding(pid: u32, start_time: u64) -> LeaseBinding {
        LeaseBinding {
            tool_use_id: "toolu_01".into(),
            bound_at_ms: REPORT_MS,
            root: Some(BoundProcess { pid, start_time }),
            guard: false,
            ended: false,
        }
    }

    /// Explorer runs a terminal running the session's claude.exe (PID 10) and allotd.
    fn base() -> Vec<RawProcess> {
        vec![
            raw_process(1, None, "explorer.exe", 1),
            raw_process(2, Some(1), "WindowsTerminal.exe", 20),
            raw_process(10, Some(2), "claude.exe", 50),
            raw_process(11, Some(10), "allot-mcp.exe", 51),
            raw_process(ALLOTD, Some(11), "allotd.exe", 52),
        ]
    }

    fn with(extra: &[RawProcess]) -> ProcessTable {
        let mut processes = base();
        processes.extend_from_slice(extra);
        ProcessTable::new(&processes)
    }

    /// Session A (PID 10) holds the lease; `others` hold other leases.
    fn protected(table: &ProcessTable, others: &[Holder]) -> Protected {
        Protected::new(table, &holder(10, 50), others, ALLOTD)
    }

    fn plan(table: &ProcessTable, binding: &LeaseBinding) -> Result<KillPlan, KillRefusal> {
        KillPlan::new(binding, table, protected(table, &[]))
    }

    fn pids(targets: &[KillTarget]) -> Vec<u32> {
        targets.iter().map(|target| target.pid).collect()
    }

    /// A Bash command: Git's bash launcher, the MSYS bash, its console host, and a build.
    fn bash_command() -> Vec<RawProcess> {
        vec![
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(21, Some(20), "conhost.exe", 101),
            raw_process(22, Some(20), "bash.exe", 101),
            raw_process(23, Some(22), "cargo.exe", 102),
            raw_process(24, Some(23), "rustc.exe", 103),
            raw_process(25, Some(23), "rustc.exe", 103),
        ]
    }

    #[test]
    fn test_plan_covers_nested_shells_root_first() {
        let table = with(&bash_command());
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        let targets = plan.sweep(&table);
        assert_eq!(pids(&targets), [20, 21, 22, 23, 24, 25]);
        let depths: Vec<u32> = targets.iter().map(|target| target.depth).collect();
        assert_eq!(depths, [0, 1, 1, 2, 3, 3]);
        assert!(plan.spared().is_empty());
    }

    /// A script (PID 22) running `allot guard` (PID 26), which runs a build (PID 27).
    fn guarded_command() -> Vec<RawProcess> {
        vec![
            raw_process(20, Some(10), "bash.exe", 101),
            raw_process(22, Some(20), "bash.exe", 101),
            raw_process(26, Some(22), CLI_EXE, 102),
            raw_process(27, Some(26), "cargo.exe", 102),
            raw_process(28, Some(27), "rustc.exe", 103),
        ]
    }

    fn guard_binding() -> LeaseBinding {
        LeaseBinding::guard(
            BoundProcess {
                pid: 26,
                start_time: 102,
            },
            REPORT_MS + 1_500,
        )
    }

    #[test]
    fn test_plan_of_a_guard_takes_its_tree_but_not_the_guard_or_the_script() {
        let table = with(&guarded_command());
        let mut plan = plan(&table, &guard_binding()).unwrap();
        let targets = plan.sweep(&table);
        assert_eq!(pids(&targets), [27, 28]);
        let depths: Vec<u32> = targets.iter().map(|target| target.depth).collect();
        assert_eq!(depths, [0, 1]);
        assert!(plan.spared().is_empty());
    }

    #[test]
    fn test_plan_of_a_guard_takes_a_child_it_starts_after_the_plan() {
        let mut processes = guarded_command();
        processes.truncate(3);
        let mut plan = plan(&with(&processes), &guard_binding()).unwrap();
        assert!(plan.planned().is_empty());
        let targets = plan.sweep(&with(&guarded_command()));
        assert_eq!(pids(&targets), [27, 28]);
    }

    #[test]
    fn test_plan_of_a_guard_that_exited_is_refused_softly() {
        let mut processes = guarded_command();
        processes.truncate(2);
        assert_eq!(
            plan(&with(&processes), &guard_binding()).unwrap_err(),
            KillRefusal::RootGone { pid: 26 }
        );
    }

    #[test]
    fn test_plan_leaves_the_session_and_siblings_alone() {
        let mut extra = bash_command();
        extra.push(raw_process(30, Some(10), "cmd.exe", 104));
        extra.push(raw_process(31, Some(2), "pwsh.exe", 104));
        let table = with(&extra);
        let plan = plan(&table, &binding(22, 101)).unwrap();
        assert_eq!(pids(plan.planned()), [22, 23, 24, 25]);
    }

    #[test]
    fn test_plan_refuses_without_a_bound_root() {
        let table = with(&bash_command());
        let mut unbound = binding(20, 101);
        unbound.root = None;
        assert_eq!(plan(&table, &unbound).unwrap_err(), KillRefusal::NotBound);
    }

    #[test]
    fn test_plan_refuses_a_reused_root_pid() {
        let table = with(&bash_command());
        assert_eq!(
            plan(&table, &binding(20, 99)).unwrap_err(),
            KillRefusal::RootGone { pid: 20 }
        );
        assert_eq!(
            plan(&table, &binding(77, 101)).unwrap_err(),
            KillRefusal::RootGone { pid: 77 }
        );
    }

    #[test]
    fn test_plan_refuses_the_holder_its_ancestors_and_allot_binaries() {
        let table = with(&bash_command());
        for (pid, start_time, name) in [
            (10, 50, "claude.exe"),
            (2, 20, "WindowsTerminal.exe"),
            (1, 1, "explorer.exe"),
            (11, 51, "allot-mcp.exe"),
            (ALLOTD, 52, "allotd.exe"),
        ] {
            let mut root = binding(pid, start_time);
            root.bound_at_ms = 0;
            assert_eq!(
                plan(&table, &root).unwrap_err(),
                KillRefusal::RootProtected {
                    pid,
                    name: name.into()
                },
                "{name}"
            );
        }
    }

    #[test]
    fn test_plan_refuses_another_sessions_holder_as_root() {
        let table = with(&[raw_process(60, Some(10), "claude.exe", 101)]);
        let protected = protected(&table, &[holder(60, 101)]);
        assert_eq!(
            KillPlan::new(&binding(60, 101), &table, protected).unwrap_err(),
            KillRefusal::RootProtected {
                pid: 60,
                name: "claude.exe".into()
            }
        );
    }

    #[test]
    fn test_plan_refuses_a_root_older_than_the_report() {
        let table = with(&[raw_process(20, Some(10), "node.exe", 90)]);
        assert_eq!(
            plan(&table, &binding(20, 90)).unwrap_err(),
            KillRefusal::RootOlderThanReport {
                pid: 20,
                name: "node.exe".into()
            }
        );
    }

    #[test]
    fn test_plan_takes_all_of_a_shell_that_waited_for_the_command() {
        // Git's launcher and interpreter started before the report, the build after it.
        let table = with(&[
            raw_process(20, Some(10), "bash.exe", 97),
            raw_process(22, Some(20), "bash.exe", 97),
            raw_process(23, Some(22), "cargo.exe", 102),
        ]);
        let plan = plan(&table, &binding(20, 97)).unwrap();
        assert_eq!(pids(plan.planned()), [20, 22, 23]);
        assert!(plan.spared().is_empty());
    }

    #[test]
    fn test_plan_refuses_a_shell_that_waited_too_long() {
        let table = with(&[raw_process(20, Some(10), "bash.exe", 30)]);
        assert_eq!(
            plan(&table, &binding(20, 30)).unwrap_err(),
            KillRefusal::RootOlderThanReport {
                pid: 20,
                name: "bash.exe".into()
            }
        );
    }

    #[test]
    fn test_plan_spares_a_nested_claude_that_holds_no_lease() {
        // The command runs `claude -p` without the allot MCP server, so no lease names it.
        let mut extra = bash_command();
        extra.push(raw_process(40, Some(22), SESSION_ROOTS[0], 104));
        extra.push(raw_process(41, Some(40), "node.exe", 105));
        let table = with(&extra);
        let plan = plan(&table, &binding(20, 101)).unwrap();
        assert_eq!(pids(plan.planned()), [20, 21, 22, 23, 24, 25]);
        let spared: Vec<(u32, SpareReason)> = plan
            .spared()
            .iter()
            .map(|spared| (spared.pid, spared.reason))
            .collect();
        assert_eq!(spared, [(40, SpareReason::Protected)]);
    }

    #[test]
    fn test_plan_skips_a_holder_inside_the_subtree() {
        // The command runs a nested `claude -p` session that holds a lease of its own.
        let mut extra = bash_command();
        extra.push(raw_process(40, Some(22), "claude.exe", 104));
        extra.push(raw_process(41, Some(40), "bash.exe", 105));
        extra.push(raw_process(42, Some(40), CLI_EXE, 105));
        extra.push(raw_process(43, Some(22), &CLI_EXE.to_uppercase(), 104));
        let table = with(&extra);
        let others = [holder(40, 104)];
        let plan = KillPlan::new(&binding(20, 101), &table, protected(&table, &others)).unwrap();
        assert_eq!(pids(plan.planned()), [20, 21, 22, 23, 24, 25]);
        let spared: Vec<(u32, SpareReason)> = plan
            .spared()
            .iter()
            .map(|spared| (spared.pid, spared.reason))
            .collect();
        assert_eq!(
            spared,
            [(40, SpareReason::Protected), (43, SpareReason::Protected)]
        );
    }

    #[test]
    fn test_plan_keeps_overlapping_leases_apart() {
        // Session A (PID 10) and session B (PID 60) each run a build.
        let mut extra = bash_command();
        extra.extend([
            raw_process(60, Some(2), "claude.exe", 70),
            raw_process(61, Some(60), "cmd.exe", 101),
            raw_process(62, Some(61), "pwsh.exe", 101),
            raw_process(63, Some(62), "cargo.exe", 102),
        ]);
        let table = with(&extra);
        let plan_a = KillPlan::new(
            &binding(20, 101),
            &table,
            protected(&table, &[holder(60, 70)]),
        )
        .unwrap();
        let protected_b = Protected::new(&table, &holder(60, 70), &[holder(10, 50)], ALLOTD);
        let plan_b = KillPlan::new(&binding(61, 101), &table, protected_b).unwrap();
        assert_eq!(pids(plan_a.planned()), [20, 21, 22, 23, 24, 25]);
        assert_eq!(pids(plan_b.planned()), [61, 62, 63]);
    }

    /// `process` in the strict job of session A's holder (PID 10).
    fn in_job(process: RawProcess) -> RawProcess {
        RawProcess {
            job: Some((10, 50)),
            ..process
        }
    }

    /// A lease of session A with the commands `bindings`.
    fn lease_of_a(id: i64, bindings: Vec<LeaseBinding>) -> Lease {
        Lease {
            holder: holder(10, 50),
            bindings,
            ..active_lease(id, "s10", profile(4.0, 1_024))
        }
    }

    /// The Bash call's root (PID 20) in the job, the script's tree cut from it under a dead
    /// parent (30, 31), a member older than the report (40), a process outside the job (50),
    /// the holder's own child (23), and `extra`.
    fn cut_tree(extra: &[RawProcess]) -> ProcessTable {
        let mut processes = base();
        processes[2].job = Some((10, 50));
        processes.extend([
            in_job(raw_process(20, Some(10), "bash.exe", 101)),
            in_job(raw_process(23, Some(20), "sleep.exe", 102)),
            in_job(raw_process(30, Some(29), "bash.exe", 101)),
            in_job(raw_process(31, Some(30), "python.exe", 102)),
            in_job(raw_process(40, Some(39), "node.exe", 60)),
            raw_process(50, Some(49), "python.exe", 102),
        ]);
        processes.extend_from_slice(extra);
        ProcessTable::new(&processes)
    }

    #[test]
    fn test_detached_plans_the_cut_tree_in_the_holders_job() {
        let table = cut_tree(&[]);
        let lease = lease_of_a(1, vec![binding(20, 101)]);
        let plan = KillPlan::detached(
            &lease,
            std::slice::from_ref(&lease),
            &table,
            protected(&table, &[]),
        )
        .unwrap();
        assert_eq!(pids(plan.planned()), [30, 31]);
        assert_eq!(plan.planned()[1].depth, 1);
    }

    #[test]
    fn test_detached_leaves_what_another_running_lease_may_have_started() {
        let table = cut_tree(&[in_job(raw_process(60, Some(10), "cmd.exe", 101))]);
        let lease = lease_of_a(1, vec![binding(20, 101)]);
        let report = |bound_at_ms| LeaseBinding {
            bound_at_ms,
            ..binding(60, 101)
        };

        // The other lease's command was reported before the script's tree started.
        let other = lease_of_a(2, vec![report(101_000)]);
        let leases = [lease.clone(), other];
        assert!(KillPlan::detached(&lease, &leases, &table, protected(&table, &[])).is_none());

        // It was reported after: the tree can only be this lease's.
        let other = lease_of_a(2, vec![report(103_500)]);
        let leases = [lease.clone(), other];
        let plan = KillPlan::detached(&lease, &leases, &table, protected(&table, &[])).unwrap();
        assert_eq!(pids(plan.planned()), [30, 31]);
    }

    #[test]
    fn test_detached_is_none_without_a_report_or_job_members() {
        let table = cut_tree(&[]);
        let unbound = lease_of_a(1, Vec::new());
        assert!(KillPlan::detached(&unbound, &[], &table, protected(&table, &[])).is_none());

        let table = with(&bash_command());
        let lease = lease_of_a(1, vec![binding(20, 101)]);
        assert!(KillPlan::detached(&lease, &[], &table, protected(&table, &[])).is_none());
    }

    #[test]
    fn test_plan_skips_children_whose_parent_pid_was_reused() {
        // PID 23 belonged to an older process; this child names it but predates cargo.
        let mut extra = bash_command();
        extra.push(raw_process(26, Some(23), "svchost.exe", 30));
        let table = with(&extra);
        let plan = plan(&table, &binding(20, 101)).unwrap();
        assert!(!pids(plan.planned()).contains(&26));
    }

    #[test]
    fn test_sweep_finds_children_of_killed_parents_and_drops_reused_pids() {
        let table = with(&bash_command());
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        plan.sweep(&table);

        // After the first sweep: the shells are gone, cargo started one more rustc before
        // dying, rustc 24's PID was reused by an unrelated process, and rustc 25 survived.
        let after = with(&[
            raw_process(24, Some(1), "notepad.exe", 110),
            raw_process(25, Some(23), "rustc.exe", 103),
            raw_process(26, Some(23), "rustc.exe", 109),
            raw_process(27, Some(26), "link.exe", 109),
        ]);
        let targets = plan.sweep(&after);
        assert_eq!(pids(&targets), [25, 26, 27]);
        assert_eq!(targets[1].depth, 3);
        assert!(plan.sweep(&with(&[])).is_empty());
    }

    #[test]
    fn test_sweep_skips_children_of_a_process_that_took_a_killed_parents_pid() {
        let table = with(&bash_command());
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        plan.sweep(&table);

        // Cargo (23) died; another session's cmd.exe got PID 23 and started a build of its own,
        // while rustc 25 from the killed cargo survived.
        let after = with(&[
            raw_process(23, Some(2), "cmd.exe", 120),
            raw_process(25, Some(23), "rustc.exe", 103),
            raw_process(28, Some(23), "rustc.exe", 121),
        ]);
        assert_eq!(pids(&plan.sweep(&after)), [25]);
    }

    /// The Unix machine: systemd (1) runs the user's manager (2), which adopts orphans, and a
    /// terminal's fish (4, leading session 4) runs the session's claude (10) and allotd.
    fn unix_base() -> Vec<(RawProcess, u32)> {
        vec![
            (raw_process(1, None, "systemd", 1), 1),
            (raw_process(2, Some(1), "systemd", 2), 2),
            (raw_process(3, Some(2), "konsole", 20), 2),
            (raw_process(4, Some(3), "fish", 20), 4),
            (raw_process(10, Some(4), "claude", 50), 4),
            (raw_process(11, Some(10), "allot-mcp", 51), 4),
            (raw_process(ALLOTD, Some(2), "allotd", 52), 2),
        ]
    }

    /// A Bash command: Claude Code's zsh leads session 20 and runs a build.
    fn zsh_command() -> Vec<(RawProcess, u32)> {
        vec![
            (raw_process(20, Some(10), "zsh", 101), 20),
            (raw_process(21, Some(20), "cargo", 102), 20),
            (raw_process(22, Some(21), "rustc", 103), 20),
        ]
    }

    /// The table and the session IDs of `processes` (each with its session) on the Unix base.
    fn unix(processes: &[(RawProcess, u32)]) -> (ProcessTable, Sessions) {
        let all: Vec<(RawProcess, u32)> = unix_base()
            .into_iter()
            .chain(processes.iter().cloned())
            .collect();
        let raw: Vec<RawProcess> = all.iter().map(|(process, _)| process.clone()).collect();
        let sessions = all
            .iter()
            .map(|(process, session)| (process.pid, *session))
            .collect();
        (ProcessTable::new(&raw), sessions)
    }

    #[test]
    fn test_unix_sweep_adopts_orphans_of_the_command_session_only() {
        let mut extra = zsh_command();
        extra.extend([
            // A server the build started in the background, orphaned by its dead parent.
            (raw_process(23, Some(2), "node", 102), 20),
            (raw_process(24, Some(23), "esbuild", 103), 20),
            // Orphans of the user's manager and of the terminal's session.
            (raw_process(30, Some(2), "pipewire", 105), 2),
            (raw_process(31, Some(2), "ssh-agent", 105), 4),
        ]);
        let (table, sessions) = unix(&extra);
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        assert_eq!(pids(plan.planned()), [20, 21, 22]);

        let targets = plan.sweep_sessions(&table, &sessions);
        assert_eq!(pids(&targets), [20, 21, 23, 22, 24]);
        let depths: Vec<u32> = targets.iter().map(|target| target.depth).collect();
        assert_eq!(depths, [0, 1, 1, 2, 2]);
        assert!(plan.spared().is_empty());
    }

    #[test]
    fn test_unix_sweep_follows_a_session_after_its_leader_exits() {
        let (table, sessions) = unix(&zsh_command());
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        plan.sweep_sessions(&table, &sessions);

        // zsh and cargo are gone; rustc was re-parented, and cargo started a linker first.
        let (after, sessions) = unix(&[
            (raw_process(22, Some(2), "rustc", 103), 20),
            (raw_process(25, Some(2), "cc", 104), 20),
        ]);
        assert_eq!(pids(&plan.sweep_sessions(&after, &sessions)), [25, 22]);
    }

    #[test]
    fn test_unix_sweep_ignores_a_session_whose_leader_pid_was_reused() {
        let (table, sessions) = unix(&zsh_command());
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        plan.sweep_sessions(&table, &sessions);

        // Session 20 ended, and PID 20 now leads a new session of an unrelated login.
        let (after, sessions) = unix(&[
            (raw_process(20, Some(1), "sshd-session", 120), 20),
            (raw_process(26, Some(1), "fish", 121), 20),
        ]);
        assert!(plan.sweep_sessions(&after, &sessions).is_empty());
    }

    #[test]
    fn test_unix_sweep_adopts_orphans_of_nested_sessions() {
        // Under Claude Code's sandbox: bwrap leads session 20, the inner bwrap session 21.
        let (table, sessions) = unix(&[
            (raw_process(20, Some(10), "bwrap", 101), 20),
            (raw_process(21, Some(20), "bwrap", 101), 21),
            (raw_process(22, Some(21), "zsh", 101), 21),
            (raw_process(23, Some(22), "cargo", 102), 21),
            (raw_process(24, Some(2), "node", 103), 21),
        ]);
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        let targets = plan.sweep_sessions(&table, &sessions);
        assert_eq!(pids(&targets), [20, 21, 22, 24, 23]);
        assert_eq!(targets[3].depth, 2);
    }

    #[test]
    fn test_unix_sweep_spares_a_nested_claude_with_its_session_members() {
        let mut extra = zsh_command();
        extra.extend([
            // A nested session in the build's session, with its MCP server and a command.
            (raw_process(40, Some(21), "claude", 104), 20),
            (raw_process(41, Some(40), "node", 105), 20),
            (raw_process(42, Some(40), "zsh", 106), 42),
            (raw_process(43, Some(2), "node", 106), 42),
        ]);
        let (table, sessions) = unix(&extra);
        let others = [holder(40, 104)];
        let mut plan =
            KillPlan::new(&binding(20, 101), &table, protected(&table, &others)).unwrap();
        assert_eq!(pids(&plan.sweep_sessions(&table, &sessions)), [20, 21, 22]);
        let spared: Vec<(u32, SpareReason)> = plan
            .spared()
            .iter()
            .map(|spared| (spared.pid, spared.reason))
            .collect();
        assert_eq!(spared, [(40, SpareReason::Protected)]);
    }

    #[test]
    fn test_unix_sweep_spares_session_members_older_than_the_report() {
        let mut extra = zsh_command();
        extra.push((raw_process(27, Some(2), "make", 90), 20));
        let (table, sessions) = unix(&extra);
        let mut plan = plan(&table, &binding(20, 101)).unwrap();
        assert_eq!(pids(&plan.sweep_sessions(&table, &sessions)), [20, 21, 22]);
        assert_eq!(plan.spared()[0].reason, SpareReason::OlderThanReport);
    }
}
