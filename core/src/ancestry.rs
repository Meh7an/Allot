use std::collections::{HashMap, HashSet};

use allot_shared::types::Holder;

use crate::process::ProcessTable;

/// The most processes a host chain holds, the holder included. The deepest chain the job-links
/// spikes recorded is five long (macOS iTerm2: `claude` < fish < login < `iTermServer` <
/// `iTerm2`); the rest leaves room for tmux, ssh or nested shells.
pub const HOST_CHAIN_CAP: usize = 16;

/// One process as seen by the ancestry walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessNode {
    /// Process ID.
    pub pid: u32,
    /// Parent process ID as recorded by the OS, if any.
    pub parent_pid: Option<u32>,
    /// Executable name, for example `claude.exe`.
    pub name: String,
    /// Full executable path when the OS allows reading it.
    pub exe: Option<String>,
    /// Start time in seconds since the Unix epoch.
    pub start_time: u64,
}

/// Returns the process `start` followed by its ancestors, nearest first.
///
/// The walk stops at the first parent that cannot be looked up, at a cycle, or at a parent
/// that started after its child. Windows reuses PIDs and never updates a child's parent PID,
/// so a "parent" younger than its child is an unrelated process that inherited a dead
/// parent's PID.
pub fn ancestry<F>(start: u32, lookup: F) -> Vec<ProcessNode>
where
    F: Fn(u32) -> Option<ProcessNode>,
{
    walk(lookup(start), usize::MAX, &lookup)
}

/// Returns the process `pid` that started at `start_time` followed by its ancestors, nearest
/// first, at most [`HOST_CHAIN_CAP`] of them: the apps that may host a lease holder's window.
///
/// Empty when `pid` is not running or now belongs to a process that started at another time.
/// A parent that has exited ends the chain early, as in [`ancestry`]; a short chain is valid.
pub fn host_chain<F>(pid: u32, start_time: u64, lookup: F) -> Vec<ProcessNode>
where
    F: Fn(u32) -> Option<ProcessNode>,
{
    let first = lookup(pid).filter(|node| node.start_time == start_time);
    walk(first, HOST_CHAIN_CAP, &lookup)
}

/// `first` followed by its ancestors, nearest first, at most `cap` of them.
fn walk<F>(first: Option<ProcessNode>, cap: usize, lookup: &F) -> Vec<ProcessNode>
where
    F: Fn(u32) -> Option<ProcessNode>,
{
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut next = first;
    while let Some(node) = next {
        if chain.len() >= cap || !seen.insert(node.pid) {
            break;
        }
        next = node
            .parent_pid
            .and_then(lookup)
            .filter(|parent| parent.start_time <= node.start_time);
        chain.push(node);
    }
    chain
}

/// The host chains of lease holders, walked once per holder and kept while it runs.
///
/// Kept because a parent may exit after the walk, such as a shell between the holder and its
/// terminal: a new walk would stop at the gap, while the kept chain still reaches the app.
#[derive(Debug, Default)]
pub struct HostChains {
    walked: HashMap<(u32, u64), Vec<ProcessNode>>,
}

impl HostChains {
    /// The host chain of each of `holders`, in the same order, from the processes of `table`
    /// still running; empty for a holder that is not. Forgets every other holder.
    pub fn chains(&mut self, holders: &[&Holder], table: &ProcessTable) -> Vec<Vec<ProcessNode>> {
        let keys: HashSet<(u32, u64)> = holders.iter().map(|holder| key(holder)).collect();
        self.walked.retain(|walked, _| keys.contains(walked));
        holders
            .iter()
            .map(|holder| self.chain(holder, table))
            .collect()
    }

    fn chain(&mut self, holder: &Holder, table: &ProcessTable) -> Vec<ProcessNode> {
        if !table.is_running(holder.pid, holder.pid_start_time) {
            return Vec::new();
        }
        self.walked
            .entry(key(holder))
            .or_insert_with(|| {
                host_chain(holder.pid, holder.pid_start_time, |pid| {
                    table.get(pid).cloned()
                })
            })
            .iter()
            .filter(|node| table.is_running(node.pid, node.start_time))
            .cloned()
            .collect()
    }
}

fn key(holder: &Holder) -> (u32, u64) {
    (holder.pid, holder.pid_start_time)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use allot_shared::types::SessionKey;

    use super::*;
    use crate::{sampler::RawProcess, test_support::raw_process};

    fn node(pid: u32, parent_pid: Option<u32>, start_time: u64) -> ProcessNode {
        ProcessNode {
            pid,
            parent_pid,
            name: format!("p{pid}"),
            exe: None,
            start_time,
        }
    }

    fn walk(start: u32, nodes: &[ProcessNode]) -> Vec<u32> {
        let table: HashMap<u32, ProcessNode> = nodes.iter().map(|n| (n.pid, n.clone())).collect();
        ancestry(start, |pid| table.get(&pid).cloned())
            .iter()
            .map(|n| n.pid)
            .collect()
    }

    fn host(pid: u32, start_time: u64, nodes: &[ProcessNode]) -> Vec<u32> {
        let table: HashMap<u32, ProcessNode> = nodes.iter().map(|n| (n.pid, n.clone())).collect();
        host_chain(pid, start_time, |pid| table.get(&pid).cloned())
            .iter()
            .map(|n| n.pid)
            .collect()
    }

    fn holder(pid: u32, start_time: u64) -> Holder {
        Holder {
            session: SessionKey("s".into()),
            pid,
            pid_start_time: start_time,
        }
    }

    fn pids(chain: &[ProcessNode]) -> Vec<u32> {
        chain.iter().map(|n| n.pid).collect()
    }

    /// Holder 30 < shell 20 < terminal 10, all running.
    fn terminal() -> Vec<RawProcess> {
        vec![
            raw_process(10, None, "WindowsTerminal.exe", 100),
            raw_process(20, Some(10), "pwsh.exe", 200),
            raw_process(30, Some(20), "claude.exe", 300),
        ]
    }

    #[test]
    fn test_ancestry_linear_chain_returns_nearest_first() {
        let nodes = [
            node(1, None, 10),
            node(2, Some(1), 20),
            node(3, Some(2), 30),
        ];
        assert_eq!(walk(3, &nodes), vec![3, 2, 1]);
    }

    #[test]
    fn test_ancestry_missing_parent_stops_walk() {
        let nodes = [node(2, Some(1), 20), node(3, Some(2), 30)];
        assert_eq!(walk(3, &nodes), vec![3, 2]);
    }

    #[test]
    fn test_ancestry_cycle_terminates() {
        let nodes = [node(1, Some(2), 10), node(2, Some(1), 10)];
        assert_eq!(walk(1, &nodes), vec![1, 2]);
    }

    #[test]
    fn test_ancestry_reused_parent_pid_is_rejected() {
        let nodes = [node(1, None, 50), node(3, Some(1), 30)];
        assert_eq!(walk(3, &nodes), vec![3]);
    }

    #[test]
    fn test_ancestry_parent_started_same_second_is_accepted() {
        let nodes = [node(1, None, 30), node(3, Some(1), 30)];
        assert_eq!(walk(3, &nodes), vec![3, 1]);
    }

    #[test]
    fn test_ancestry_unknown_start_returns_empty() {
        assert!(walk(9, &[]).is_empty());
    }

    #[test]
    fn test_host_chain_live_holder_starts_with_the_holder() {
        let nodes = [
            node(1, None, 10),
            node(2, Some(1), 20),
            node(3, Some(2), 30),
        ];
        assert_eq!(host(3, 30, &nodes), vec![3, 2, 1]);
    }

    #[test]
    fn test_host_chain_dead_holder_is_empty() {
        let nodes = [node(1, None, 10)];
        assert!(host(3, 30, &nodes).is_empty());
    }

    #[test]
    fn test_host_chain_reused_holder_pid_is_empty() {
        let nodes = [node(1, None, 10), node(3, Some(1), 31)];
        assert!(host(3, 30, &nodes).is_empty());
    }

    #[test]
    fn test_host_chain_reused_parent_pid_ends_the_chain() {
        let nodes = [node(1, None, 50), node(3, Some(1), 30)];
        assert_eq!(host(3, 30, &nodes), vec![3]);
    }

    #[test]
    fn test_host_chain_exited_parent_leaves_the_holder_alone() {
        let nodes = [node(3, Some(2), 30)];
        assert_eq!(host(3, 30, &nodes), vec![3]);
    }

    #[test]
    fn test_host_chain_deep_tree_stops_at_the_cap() {
        let depth = u32::try_from(HOST_CHAIN_CAP).unwrap() + 4;
        let nodes: Vec<ProcessNode> = (1..=depth)
            .map(|pid| node(pid, (pid > 1).then(|| pid - 1), u64::from(pid)))
            .collect();
        let chain = host(depth, u64::from(depth), &nodes);
        assert_eq!(chain.len(), HOST_CHAIN_CAP);
        assert_eq!(chain.first(), Some(&depth));
    }

    #[test]
    fn test_host_chains_live_holder_reaches_the_terminal() {
        let table = ProcessTable::new(&terminal());
        let chains = HostChains::default().chains(&[&holder(30, 300)], &table);
        assert_eq!(chains.len(), 1);
        assert_eq!(pids(&chains[0]), vec![30, 20, 10]);
    }

    #[test]
    fn test_host_chains_parent_exited_after_the_walk_keeps_the_terminal() {
        let mut chains = HostChains::default();
        let holder = holder(30, 300);
        chains.chains(&[&holder], &ProcessTable::new(&terminal()));

        let mut later = terminal();
        later.retain(|process| process.pid != 20);
        let chain = chains.chains(&[&holder], &ProcessTable::new(&later));
        assert_eq!(pids(&chain[0]), vec![30, 10]);
    }

    #[test]
    fn test_host_chains_reused_ancestor_pid_is_dropped() {
        let mut chains = HostChains::default();
        let holder = holder(30, 300);
        chains.chains(&[&holder], &ProcessTable::new(&terminal()));

        let mut later = terminal();
        later[0] = raw_process(10, None, "other.exe", 900);
        let chain = chains.chains(&[&holder], &ProcessTable::new(&later));
        assert_eq!(pids(&chain[0]), vec![30, 20]);
    }

    #[test]
    fn test_host_chains_dead_holder_is_empty() {
        let mut processes = terminal();
        processes.pop();
        let chains =
            HostChains::default().chains(&[&holder(30, 300)], &ProcessTable::new(&processes));
        assert!(chains[0].is_empty());
    }

    #[test]
    fn test_host_chains_reused_holder_pid_is_empty() {
        let table = ProcessTable::new(&terminal());
        let chains = HostChains::default().chains(&[&holder(30, 299)], &table);
        assert!(chains[0].is_empty());
    }

    #[test]
    fn test_host_chains_ended_holder_is_forgotten() {
        let mut chains = HostChains::default();
        let table = ProcessTable::new(&terminal());
        chains.chains(&[&holder(30, 300)], &table);
        chains.chains(&[], &table);
        assert!(chains.walked.is_empty());
    }
}
