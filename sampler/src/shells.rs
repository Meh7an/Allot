//! The shells Claude Code started for commands, told by the command lines of the holders' direct
//! children. Only those are read, and each only a few times, since a read opens the process.

use std::collections::{HashMap, HashSet};

use allot_core::{sampler::RawProcess, shell::CommandShell};
use allot_shared::types::Holder;

/// How many samples read the command line of a child that shows no mark. The first read can be too
/// early: a Unix child still shows its parent's command line until it execs, and Windows may
/// not have set up the process yet.
const READS: u8 = 3;

/// A process by PID and start time, which rules out a reused PID.
type ProcessKey = (u32, u64);

/// What the command lines read so far say about the holders' children.
#[derive(Debug, Default)]
pub(crate) struct Shells {
    holders: HashSet<ProcessKey>,
    children: HashMap<ProcessKey, Child>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Child {
    shell: Option<CommandShell>,
    reads: u8,
}

impl Shells {
    /// Looks at the children of `holders` from now on.
    pub(crate) fn track(&mut self, holders: &[Holder]) {
        self.holders = holders
            .iter()
            .map(|holder| (holder.pid, holder.pid_start_time))
            .collect();
    }

    /// Marks the command shells among one sample's `processes`. `read` returns the command lines
    /// of the PIDs it is given, and is not called when there is nothing to read.
    pub(crate) fn mark(
        &mut self,
        processes: &mut [RawProcess],
        read: impl FnOnce(&[u32]) -> HashMap<u32, Vec<String>>,
    ) {
        let holders: HashMap<u32, u64> = processes
            .iter()
            .map(|process| (process.pid, process.start_time))
            .filter(|key| self.holders.contains(key))
            .collect();
        let mut previous = std::mem::take(&mut self.children);
        self.children = processes
            .iter()
            .filter(|process| {
                process
                    .parent_pid
                    .and_then(|parent| holders.get(&parent))
                    .is_some_and(|&holder_start| holder_start <= process.start_time)
            })
            .map(|process| {
                let key = (process.pid, process.start_time);
                (key, previous.remove(&key).unwrap_or_default())
            })
            .collect();

        let unread: Vec<u32> = self
            .children
            .iter()
            .filter(|(_, child)| child.shell.is_none() && child.reads < READS)
            .map(|((pid, _), _)| *pid)
            .collect();
        if !unread.is_empty() {
            let lines = read(&unread);
            for ((pid, _), child) in &mut self.children {
                if child.shell.is_none() && child.reads < READS {
                    child.reads += 1;
                    child.shell = lines.get(pid).and_then(|args| CommandShell::of(args));
                }
            }
        }
        for process in processes {
            let child = self.children.get(&(process.pid, process.start_time));
            process.shell = child.and_then(|child| child.shell);
        }
    }
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{ResourceUsage, SessionKey};

    use super::*;

    fn process(pid: u32, parent_pid: u32, start_time: u64) -> RawProcess {
        RawProcess {
            pid,
            parent_pid: Some(parent_pid),
            name: "bash.exe".into(),
            exe: None,
            start_time,
            usage: ResourceUsage::default(),
            job: None,
            session_id: None,
            shell: None,
        }
    }

    /// The holder (PID 10), its children 20 and 30, and a grandchild.
    fn sample() -> Vec<RawProcess> {
        vec![
            process(10, 1, 50),
            process(20, 10, 60),
            process(30, 10, 61),
            process(21, 20, 60),
        ]
    }

    fn tracking(pid_start_time: u64) -> Shells {
        let mut shells = Shells::default();
        shells.track(&[Holder {
            session: SessionKey("s".into()),
            pid: 10,
            pid_start_time,
        }]);
        shells
    }

    const FRESH: &str = "source /c/a/shell-snapshots/snapshot-bash-1.sh";

    fn lines(marked: &[u32]) -> HashMap<u32, Vec<String>> {
        marked
            .iter()
            .map(|&pid| {
                (
                    pid,
                    vec!["bash".to_owned(), "-c".to_owned(), FRESH.to_owned()],
                )
            })
            .collect()
    }

    fn marked(processes: &[RawProcess]) -> Vec<u32> {
        processes
            .iter()
            .filter(|process| process.shell.is_some())
            .map(|process| process.pid)
            .collect()
    }

    #[test]
    fn test_mark_reads_only_the_holders_children_and_remembers_a_mark() {
        let mut shells = tracking(50);
        let mut processes = sample();
        shells.mark(&mut processes, |pids| {
            let mut pids = pids.to_vec();
            pids.sort_unstable();
            assert_eq!(pids, [20, 30]);
            lines(&[20, 21])
        });
        assert_eq!(marked(&processes), [20]);
        let mut again = sample();
        shells.mark(&mut again, |pids| {
            assert_eq!(pids, [30], "a known shell is not read again");
            HashMap::new()
        });
        assert_eq!(marked(&again), [20]);
    }

    #[test]
    fn test_mark_finds_a_late_mark_and_stops_reading_a_child_without_one() {
        let mut shells = tracking(50);
        shells.mark(&mut sample(), |_| HashMap::new());
        let mut processes = sample();
        shells.mark(&mut processes, |_| lines(&[20]));
        assert_eq!(marked(&processes), [20]);
        shells.mark(&mut sample(), |_| HashMap::new());
        shells.mark(&mut sample(), |pids| panic!("read {pids:?} once more"));
    }

    #[test]
    fn test_mark_ignores_a_reused_holder_pid_and_reads_a_reused_child_pid_again() {
        let mut other = tracking(49);
        other.mark(&mut sample(), |pids| {
            panic!("read {pids:?} of another holder")
        });

        let mut shells = tracking(50);
        shells.mark(&mut sample(), |_| lines(&[20]));
        let mut reused = vec![process(10, 1, 50), process(20, 10, 99)];
        shells.mark(&mut reused, |pids| {
            assert_eq!(pids, [20]);
            HashMap::new()
        });
        assert!(marked(&reused).is_empty());
    }
}
