//! The table of every running process in a sample, which liveness checks and command
//! binding read.

use std::collections::HashMap;

use allot_shared::types::Holder;

use crate::{
    ancestry::ProcessNode, ledger::ProcessLiveness, sampler::RawProcess, shell::CommandShell,
};

/// How long before its time stamp a sample's process list may have been read. A sampler stamps a
/// sample once it has also read memory, drives and GPUs, so the list can be older than its stamp
/// by as long as those reads took.
pub const READ_SKEW_MS: i64 = 1_000;

/// Every process of one sample by PID, with its parent, name, exe path, and start time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessTable {
    nodes: HashMap<u32, ProcessNode>,
    /// The holder, by PID and start time, whose strict job each process runs in (Windows).
    jobs: HashMap<u32, (u32, u64)>,
    /// The shells Claude Code started for commands, by PID.
    shells: HashMap<u32, CommandShell>,
    /// By PID and start time of a holder's child, when the first work earlier samples saw of it
    /// started, as [`crate::work::WorkWatch`] noted.
    earlier_work: HashMap<(u32, u64), u64>,
    /// When the sample was stamped, in milliseconds since the Unix epoch; `None` for a table
    /// that does not say, which is taken to be current.
    taken_at_ms: Option<i64>,
}

impl ProcessTable {
    /// The table of every process in a sample.
    pub fn new(processes: &[RawProcess]) -> Self {
        Self {
            nodes: processes
                .iter()
                .map(|process| {
                    let node = ProcessNode {
                        pid: process.pid,
                        parent_pid: process.parent_pid,
                        name: process.name.clone(),
                        exe: process.exe.clone(),
                        start_time: process.start_time,
                    };
                    (process.pid, node)
                })
                .collect(),
            jobs: processes
                .iter()
                .filter_map(|process| Some((process.pid, process.job?)))
                .collect(),
            shells: processes
                .iter()
                .filter_map(|process| Some((process.pid, process.shell?)))
                .collect(),
            earlier_work: HashMap::new(),
            taken_at_ms: None,
        }
    }

    /// The table of a sample stamped `taken_at_ms`, which [`ProcessTable::covers`] reads.
    pub fn at(processes: &[RawProcess], taken_at_ms: i64) -> Self {
        Self {
            taken_at_ms: Some(taken_at_ms),
            ..Self::new(processes)
        }
    }

    /// Whether the sample was read after `at_ms`, so that a process which was running at
    /// `at_ms` and still runs is in it. A sample read before says nothing about a process that
    /// started since.
    ///
    /// The comparison is between two readings of this machine's clock, so its resolution and
    /// its offset to the processes' own start times do not matter. A clock stepped back only
    /// holds the verdict off until the clock passes `at_ms` again, as a heartbeat deadline
    /// would be.
    pub fn covers(&self, at_ms: i64) -> bool {
        self.taken_at_ms
            .is_none_or(|taken| taken.saturating_sub(READ_SKEW_MS) >= at_ms)
    }

    /// Records what earlier samples saw holders' children start.
    pub(crate) fn set_earlier_work(&mut self, work: HashMap<(u32, u64), u64>) {
        self.earlier_work = work;
    }

    /// When the first work earlier samples saw of `node` started.
    pub(crate) fn earlier_work(&self, node: &ProcessNode) -> Option<u64> {
        self.earlier_work.get(&(node.pid, node.start_time)).copied()
    }

    /// The process with `pid`, if it was running.
    pub fn get(&self, pid: u32) -> Option<&ProcessNode> {
        self.nodes.get(&pid)
    }

    /// The holder, by PID and start time, whose strict job `pid` runs in.
    pub fn job_of(&self, pid: u32) -> Option<(u32, u64)> {
        self.jobs.get(&pid).copied()
    }

    /// The shell Claude Code started for a command as `pid`, if it is one.
    pub fn shell_of(&self, pid: u32) -> Option<CommandShell> {
        self.shells.get(&pid).copied()
    }

    /// Whether `pid` was running and started at `start_time`, which rules out a reused PID.
    pub fn is_running(&self, pid: u32, start_time: u64) -> bool {
        self.get(pid)
            .is_some_and(|node| node.start_time == start_time)
    }

    /// Direct children of `pid`, in no particular order.
    ///
    /// A process that started before `pid` is not its child even if it names `pid` as its
    /// parent: Windows reuses PIDs and never updates a child's parent PID.
    pub fn children(&self, pid: u32) -> impl Iterator<Item = &ProcessNode> {
        let parent = self.get(pid);
        parent
            .into_iter()
            .flat_map(move |parent| self.children_of(parent.pid, parent.start_time))
    }

    /// Direct children of the process `pid` that started at `start_time`, in no particular
    /// order, whether or not that process is still running: a killed parent's children keep
    /// its PID as their parent PID.
    ///
    /// When the PID now belongs to a newer process, only children that started before that
    /// process can be the dead parent's: the dead parent could not start anything after its
    /// PID was given away, so later ones are the new process's children.
    pub fn children_of(&self, pid: u32, start_time: u64) -> impl Iterator<Item = &ProcessNode> {
        let reused_at = self
            .get(pid)
            .filter(|current| current.start_time != start_time)
            .map(|current| current.start_time);
        self.nodes.values().filter(move |node| {
            node.pid != pid
                && node.parent_pid == Some(pid)
                && start_time <= node.start_time
                && reused_at.is_none_or(|reused_at| node.start_time < reused_at)
        })
    }

    /// Every process, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &ProcessNode> {
        self.nodes.values()
    }
}

impl ProcessLiveness for ProcessTable {
    fn is_alive(&self, holder: &Holder) -> bool {
        self.is_running(holder.pid, holder.pid_start_time)
    }

    fn covers(&self, at_ms: i64) -> bool {
        ProcessTable::covers(self, at_ms)
    }
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{ResourceUsage, SessionKey};

    use super::*;

    fn process(pid: u32, parent_pid: Option<u32>, start_time: u64) -> RawProcess {
        RawProcess {
            pid,
            parent_pid,
            name: format!("p{pid}.exe"),
            exe: Some(format!(r"C:\bin\p{pid}.exe")),
            start_time,
            usage: ResourceUsage::default(),
            job: None,
            session_id: None,
            shell: None,
        }
    }

    fn child_pids(table: &ProcessTable, pid: u32) -> Vec<u32> {
        let mut pids: Vec<u32> = table.children(pid).map(|node| node.pid).collect();
        pids.sort_unstable();
        pids
    }

    #[test]
    fn test_process_table_keeps_parent_exe_and_start_time() {
        let table = ProcessTable::new(&[process(1, None, 10), process(2, Some(1), 20)]);
        let node = table.get(2).unwrap();
        assert_eq!(node.parent_pid, Some(1));
        assert_eq!(node.name, "p2.exe");
        assert_eq!(node.exe.as_deref(), Some(r"C:\bin\p2.exe"));
        assert_eq!(node.start_time, 20);
        assert!(table.get(3).is_none());
    }

    #[test]
    fn test_process_table_is_running_checks_start_time() {
        let table = ProcessTable::new(&[process(7, None, 70)]);
        assert!(table.is_running(7, 70));
        assert!(!table.is_running(7, 71));
        assert!(!table.is_running(8, 70));
    }

    #[test]
    fn test_process_table_liveness_matches_holder_start_time() {
        let table = ProcessTable::new(&[process(7, None, 70)]);
        let holder = |pid_start_time| Holder {
            session: SessionKey("a".into()),
            pid: 7,
            pid_start_time,
        };
        assert!(table.is_alive(&holder(70)));
        assert!(!table.is_alive(&holder(69)));
    }

    #[test]
    fn test_process_table_covers_only_what_was_read_after_the_time_asked() {
        let table = ProcessTable::at(&[process(7, None, 70)], 10_000);
        // The list may be read up to READ_SKEW_MS before its stamp.
        assert!(table.covers(10_000 - READ_SKEW_MS));
        assert!(!table.covers(10_000 - READ_SKEW_MS + 1));
        assert!(!table.covers(10_000));
        assert!(table.covers(0));
    }

    #[test]
    fn test_process_table_without_a_stamp_covers_every_time() {
        let table = ProcessTable::new(&[process(7, None, 70)]);
        assert!(table.covers(i64::MAX));
        assert!(ProcessTable::default().covers(i64::MAX));
    }

    #[test]
    fn test_process_table_children_are_direct_only() {
        let table = ProcessTable::new(&[
            process(1, None, 10),
            process(2, Some(1), 20),
            process(3, Some(1), 30),
            process(4, Some(2), 40),
        ]);
        assert_eq!(child_pids(&table, 1), [2, 3]);
        assert_eq!(child_pids(&table, 2), [4]);
        assert!(child_pids(&table, 4).is_empty());
    }

    #[test]
    fn test_process_table_children_older_than_parent_are_skipped() {
        let table = ProcessTable::new(&[process(1, None, 50), process(2, Some(1), 30)]);
        assert!(child_pids(&table, 1).is_empty());
    }

    #[test]
    fn test_process_table_children_of_unknown_pid_are_empty() {
        let table = ProcessTable::new(&[process(2, Some(1), 30)]);
        assert!(child_pids(&table, 1).is_empty());
    }

    #[test]
    fn test_process_table_children_of_a_dead_parent_are_found_by_start_time() {
        let table = ProcessTable::new(&[process(2, Some(1), 30), process(3, Some(1), 5)]);
        let mut pids: Vec<u32> = table.children_of(1, 20).map(|node| node.pid).collect();
        pids.sort_unstable();
        assert_eq!(pids, [2]);
    }

    #[test]
    fn test_process_table_children_of_a_dead_parent_skip_the_new_owners_children() {
        // PID 1 started at 20 and died; an unrelated process got PID 1 at 40 and started 4.
        let table = ProcessTable::new(&[
            process(1, None, 40),
            process(2, Some(1), 30),
            process(4, Some(1), 45),
        ]);
        let pids: Vec<u32> = table.children_of(1, 20).map(|node| node.pid).collect();
        assert_eq!(pids, [2]);
        assert_eq!(child_pids(&table, 1), [4]);
    }

    #[test]
    fn test_process_table_self_parent_is_not_a_child() {
        let table = ProcessTable::new(&[process(4, Some(4), 10)]);
        assert!(child_pids(&table, 4).is_empty());
    }
}
