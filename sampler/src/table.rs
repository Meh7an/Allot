//! The running processes as sysinfo reports them on every OS: the process table a kill plans
//! against, and the current process's ancestry, which the CLI and MCP server use to find their
//! Claude session. Linux threads are left out; sysinfo would list each as a process.

#[cfg(unix)]
use allot_core::kill::Sessions;
use allot_core::{
    ancestry::{ProcessNode, ancestry},
    process::ProcessTable,
    sampler::RawProcess,
};
use allot_shared::{Error, Result, types::ResourceUsage};
#[cfg(unix)]
use sysinfo::ProcessStatus;
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Every running process with its parent, name, and start time; no usage or exe paths.
pub fn process_table() -> ProcessTable {
    let system = all_processes();
    let processes: Vec<RawProcess> = system.processes().values().map(to_raw).collect();
    ProcessTable::new(&processes)
}

/// The process table without zombies, which have exited already, and the session ID of
/// every process in it.
#[cfg(unix)]
pub(crate) fn process_table_with_sessions() -> (ProcessTable, Sessions) {
    let system = all_processes();
    let running: Vec<&Process> = system
        .processes()
        .values()
        .filter(|process| process.status() != ProcessStatus::Zombie)
        .collect();
    let processes: Vec<RawProcess> = running.iter().copied().map(to_raw).collect();
    let sessions = running
        .iter()
        .filter_map(|process| {
            let session = process.session_id()?;
            Some((process.pid().as_u32(), session.as_u32()))
        })
        .collect();
    (ProcessTable::new(&processes), sessions)
}

/// The start time of the process `pid`, or `None` when no process has that PID or it is a
/// zombie.
#[cfg(unix)]
pub(crate) fn running_start_time(pid: u32) -> Option<u64> {
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .filter(|process| process.status() != ProcessStatus::Zombie)
        .map(Process::start_time)
}

fn all_processes() -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    system
}

/// The Unix session `process` belongs to. On Windows sysinfo reports the logon session under
/// the same name, which ties nothing to a Claude session.
fn unix_session(process: &Process) -> Option<u32> {
    if cfg!(unix) {
        process.session_id().map(Pid::as_u32)
    } else {
        None
    }
}

fn to_raw(process: &Process) -> RawProcess {
    RawProcess {
        pid: process.pid().as_u32(),
        parent_pid: process.parent().map(Pid::as_u32),
        name: process.name().to_string_lossy().into_owned(),
        exe: None,
        start_time: process.start_time(),
        usage: ResourceUsage::default(),
        job: None,
        session_id: unix_session(process),
    }
}

/// This process followed by its ancestors, nearest first. Under Claude Code the parent is
/// the session's `claude.exe`.
///
/// # Errors
///
/// Returns [`Error::Sampler`] when the OS does not report this process's PID.
pub fn current_ancestry() -> Result<Vec<ProcessNode>> {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .without_tasks(),
    );
    let own_pid = sysinfo::get_current_pid().map_err(|error| Error::Sampler(error.into()))?;
    Ok(ancestry(own_pid.as_u32(), |pid| {
        system.process(Pid::from_u32(pid)).map(to_node)
    }))
}

fn to_node(process: &Process) -> ProcessNode {
    ProcessNode {
        pid: process.pid().as_u32(),
        parent_pid: process.parent().map(Pid::as_u32),
        name: process.name().to_string_lossy().into_owned(),
        exe: process.exe().map(|path| path.display().to_string()),
        start_time: process.start_time(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_process_table_lists_own_process_with_its_start_time() {
        let table = process_table();
        let own = table.get(std::process::id()).unwrap();
        assert!(own.start_time > 0);
        assert!(own.parent_pid.is_some());
    }

    #[test]
    fn test_raw_processes_carry_the_session_id_on_unix_only() {
        let system = all_processes();
        let own = system.process(Pid::from_u32(std::process::id())).unwrap();
        let session_id = to_raw(own).session_id;
        if cfg!(unix) {
            assert!(session_id.is_some());
        } else {
            assert_eq!(session_id, None);
        }
    }

    #[test]
    fn test_current_ancestry_starts_at_own_process() {
        let chain = current_ancestry().unwrap();
        assert_eq!(chain[0].pid, std::process::id());
        assert!(
            chain.len() >= 2,
            "test runner should have a parent: {chain:?}"
        );
    }
}
