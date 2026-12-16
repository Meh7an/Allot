//! What the shells of a holder have started, kept across samples.
//!
//! Claude Code may start a shell before the command it runs: the shell waits without starting
//! anything until it is handed one. Its first work therefore tells a shell that runs a command
//! from one that still waits, and when that work started tells which reports it can follow.

use std::collections::HashMap;

use allot_shared::types::Holder;

use crate::{
    ancestry::ProcessNode,
    binding::is_excluded,
    classifier::{SHELLS, program_name},
    process::ProcessTable,
};

/// The shells `cmd.exe` starts to run the PowerShell tool's commands.
const POWERSHELLS: [&str; 2] = ["powershell", "pwsh"];

/// Remembers, between samples, when the first work of each holder's child started.
#[derive(Debug, Clone, Default)]
pub struct WorkWatch {
    /// By PID and start time of a holder's direct child, in seconds since the Unix epoch.
    first: HashMap<(u32, u64), u64>,
}

impl WorkWatch {
    /// Feeds one sample: notes what the children of each of `holders` run, and tells `table`
    /// what they ran before, as [`started_at`] reads it.
    pub fn observe(&mut self, table: &mut ProcessTable, holders: &[Holder]) {
        let previous = std::mem::take(&mut self.first);
        for holder in holders {
            if !table.is_running(holder.pid, holder.pid_start_time) {
                continue;
            }
            for child in table.children(holder.pid) {
                let key = (child.pid, child.start_time);
                let earliest = previous.get(&key).copied();
                if let Some(first) = earliest.into_iter().chain(running(table, child)).min() {
                    self.first.insert(key, first);
                }
            }
        }
        table.set_earlier_work(self.first.clone());
    }
}

/// When the earliest work seen of `child`, a direct child of a holder, started, in seconds
/// since the Unix epoch; `None` for a shell that was never seen to start anything.
pub fn started_at(table: &ProcessTable, child: &ProcessNode) -> Option<u64> {
    table
        .earlier_work(child)
        .into_iter()
        .chain(running(table, child))
        .min()
}

/// Whether `node` is a shell, which may only be waiting for its command.
pub fn is_shell(node: &ProcessNode) -> bool {
    SHELLS.contains(&program_name(&node.name).as_str())
}

/// When the earliest work of `child` that runs now started.
///
/// A child that is no shell is work itself. Under a shell, console hosts, `allot` binaries and
/// the interpreter a launcher starts (`bash.exe` under Git's `bash.exe`, PowerShell under
/// `cmd.exe`) are not work, though what they start is.
fn running(table: &ProcessTable, child: &ProcessNode) -> Option<u64> {
    if is_excluded(&child.name) {
        return None;
    }
    if !is_shell(child) {
        return Some(child.start_time);
    }
    let launcher = program_name(&child.name);
    let mut pending: Vec<&ProcessNode> = table.children(child.pid).collect();
    let mut earliest: Option<u64> = None;
    while let Some(node) = pending.pop() {
        pending.extend(table.children(node.pid));
        let interpreter = node.parent_pid == Some(child.pid) && {
            let name = program_name(&node.name);
            name == launcher || (launcher == "cmd" && POWERSHELLS.contains(&name.as_str()))
        };
        if !interpreter && !is_excluded(&node.name) {
            earliest = earliest.into_iter().chain([node.start_time]).min();
        }
    }
    earliest
}

#[cfg(test)]
mod tests {
    use allot_shared::{platform::CLI_EXE, types::SessionKey};

    use super::*;
    use crate::{sampler::RawProcess, test_support::raw_process};

    fn holder() -> Holder {
        Holder {
            session: SessionKey("s".into()),
            pid: 10,
            pid_start_time: 50,
        }
    }

    fn table(extra: &[RawProcess]) -> ProcessTable {
        let mut processes = vec![raw_process(10, Some(1), "claude.exe", 50)];
        processes.extend_from_slice(extra);
        ProcessTable::new(&processes)
    }

    fn started(table: &ProcessTable, pid: u32) -> Option<u64> {
        started_at(table, table.get(pid).unwrap())
    }

    #[test]
    fn test_started_at_is_none_for_a_shell_that_only_waits() {
        let table = table(&[
            raw_process(20, Some(10), "bash.exe", 100),
            raw_process(21, Some(20), "bash.exe", 101),
            raw_process(22, Some(21), CLI_EXE, 102),
            raw_process(30, Some(10), "cmd.exe", 100),
            raw_process(31, Some(30), "pwsh.exe", 101),
        ]);
        assert_eq!(started(&table, 20), None);
        assert_eq!(started(&table, 30), None);
    }

    #[test]
    fn test_started_at_takes_what_runs_below_the_interpreter() {
        let table = table(&[
            raw_process(20, Some(10), "bash.exe", 100),
            raw_process(21, Some(20), "bash.exe", 100),
            raw_process(22, Some(21), "bash.exe", 107),
            raw_process(23, Some(22), "cargo.exe", 108),
            raw_process(30, Some(10), "cargo.exe", 104),
        ]);
        assert_eq!(started(&table, 20), Some(107));
        // A child that is no shell is the work itself.
        assert_eq!(started(&table, 30), Some(104));
    }

    #[test]
    fn test_observe_remembers_work_that_has_exited() {
        let mut watch = WorkWatch::default();
        let shell = raw_process(20, Some(10), "bash.exe", 100);
        let work = raw_process(22, Some(20), "sleep.exe", 101);
        let mut first = table(&[shell.clone(), work]);
        watch.observe(&mut first, &[holder()]);
        let mut second = table(&[shell]);
        watch.observe(&mut second, &[holder()]);
        assert_eq!(started(&second, 20), Some(101));
    }
}
