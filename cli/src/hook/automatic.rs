//! The lease `pre-tool` takes for a heavy command when `hook.automatic_leases` is on. It asks
//! allotd for it with one request that names the tool call, so allotd ties the lease to the call
//! and ends it with the command; the hook never binds it. The request does not wait: a lease
//! that is not granted at once is released again and the command is denied as it is without the
//! setting.

use allot_client::ClientError;
use allot_core::ancestry::ProcessNode;
use allot_shared::{
    api::{AcquireRequest, ProfileSpec},
    platform::SESSION_ROOTS,
    types::{AutomaticCall, Holder, JobClass, LeaseKind, LeaseState, SessionKey},
};

use super::HookDaemon;

/// What asking allotd for an automatic lease came to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// The lease is active and tied to the call: the command runs under it.
    Active,
    /// There is no lease: no room right now, allotd refused the request, or allotd is too old to
    /// make automatic leases. Any request left behind has been released.
    Declined,
}

/// The heavy command an automatic lease is for.
#[derive(Debug)]
pub(super) struct Call {
    pub holder: Holder,
    pub tool_use_id: String,
    pub cwd: Option<String>,
    pub class: JobClass,
    pub command: String,
}

/// Asks allotd, within one request, for an automatic lease for `call`.
///
/// # Errors
///
/// Fails when allotd does not answer, or answers with something other than an error status;
/// whatever it did with the request, it ends the lease of a hook that stopped listening.
pub(super) fn take<D: HookDaemon>(daemon: &D, call: Call) -> allot_client::Result<Taken> {
    let session = call.holder.session.clone();
    let request = AcquireRequest {
        holder: call.holder,
        profile: ProfileSpec::Class(call.class),
        min_cores: None,
        min_ram_mb: None,
        kind: LeaseKind::Normal,
        label: call.command,
        cwd: call.cwd,
        wait_timeout_secs: 0,
        automatic: Some(AutomaticCall::new(&call.tool_use_id)),
    };
    let lease = match daemon.acquire(&request) {
        Ok(answer) => answer.lease,
        // allotd understood the request and refused it, which leaves nothing to release.
        Err(ClientError::Http { .. }) => return Ok(Taken::Declined),
        Err(error) => return Err(error),
    };
    // An allotd from before automatic leases drops the mark and keeps an explicit lease that
    // would never end with the command, and its version is no help: the build that added the
    // mark kept the version. The answer says whether the mark was kept.
    let tied = lease
        .automatic
        .as_ref()
        .is_some_and(|mark| mark.tool_use_id == call.tool_use_id);
    if tied && lease.state == LeaseState::Active {
        return Ok(Taken::Active);
    }
    if matches!(lease.state, LeaseState::Queued | LeaseState::Active) {
        // A failed release leaves a request that expires unheard, or a lease the idle release
        // ends; either way the command is denied.
        let _ = daemon.release(lease.id, &session);
    }
    Ok(Taken::Declined)
}

/// The holder of a session's leases: the nearest ancestor of the hook that is Claude Code,
/// either by its name or because it is the process `CLAUDE_PID` names. `None` when no ancestor
/// is, so the hook asks for no lease that nothing would keep alive.
pub(super) fn holder(
    chain: &[ProcessNode],
    session: &SessionKey,
    claude_pid: Option<&str>,
) -> Option<Holder> {
    let claude_pid: Option<u32> = claude_pid.and_then(|pid| pid.trim().parse().ok());
    let node = chain.iter().skip(1).find(|node| {
        claude_pid == Some(node.pid)
            || SESSION_ROOTS
                .iter()
                .any(|root| node.name.eq_ignore_ascii_case(root))
    })?;
    Some(Holder {
        session: session.clone(),
        pid: node.pid,
        pid_start_time: node.start_time,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(pid: u32, name: &str) -> ProcessNode {
        ProcessNode {
            pid,
            parent_pid: None,
            name: name.into(),
            exe: None,
            start_time: 1_793_000_000 + u64::from(pid),
        }
    }

    fn session() -> SessionKey {
        SessionKey("3f2a".into())
    }

    #[test]
    fn test_holder_is_the_nearest_claude_ancestor() {
        let chain = [
            node(30, "allot.exe"),
            node(20, SESSION_ROOTS[0]),
            node(10, SESSION_ROOTS[0]),
        ];
        let holder = holder(&chain, &session(), None).unwrap();
        assert_eq!(holder.pid, 20);
        assert_eq!(holder.pid_start_time, 1_793_000_020);
        assert_eq!(holder.session, session());
    }

    #[test]
    fn test_holder_follows_claude_pid_when_the_name_differs() {
        let chain = [node(30, "allot.exe"), node(20, "node.exe")];
        assert_eq!(holder(&chain, &session(), None), None);
        assert_eq!(holder(&chain, &session(), Some("21")), None);
        assert_eq!(holder(&chain, &session(), Some(" 20 ")).unwrap().pid, 20);
        assert_eq!(holder(&chain, &session(), Some("bad")), None);
    }

    #[test]
    fn test_holder_is_never_the_hook_itself() {
        let chain = [node(30, SESSION_ROOTS[0])];
        assert_eq!(holder(&chain, &session(), Some("30")), None);
    }
}
