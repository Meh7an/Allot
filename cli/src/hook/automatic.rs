//! The lease `pre-tool` takes for a heavy command when `hook.automatic_leases` is on. It asks
//! allotd for it with one request that names the tool call, so allotd ties the lease to the call
//! and ends it with the command; the hook never binds it.
//!
//! The same request waits for room, for `hook.wait_secs` and never past the hook's own timeout.
//! A lease still queued by then is left to Claude: allotd keeps its place, the command is
//! blocked, and the reason tells Claude to wait for the lease with `acquire_lease` and then run
//! the command again, which claims it (see [`claimable`]).

use std::{fmt::Write as _, time::Duration};

use allot_client::ClientError;
use allot_core::ancestry::ProcessNode;
use allot_shared::{
    api::{AcquireRequest, ProfileSpec, Verdict},
    platform::SESSION_ROOTS,
    types::{AutomaticCall, EndCause, Holder, JobClass, Lease, LeaseKind, LeaseState, SessionKey},
};

use super::{AUTOMATIC_REQUEST_TIMEOUT, HookDaemon, MCP_SERVER};

/// Time kept back from the hook's timeout for starting up, the notices and printing the answer.
const HOOK_MARGIN: Duration = Duration::from_secs(2);

/// What asking allotd for an automatic lease came to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// The lease is active and tied to the call: the command runs under it.
    Active,
    /// The command must not run now, and the reason (for Claude) says why: the lease is still
    /// queued and waits for the call that claims it, or the user removed it from the queue.
    Blocked(String),
    /// There is no lease: allotd refused the request, ended it, or is too old to make automatic
    /// leases. Any request left behind has been released.
    Declined,
}

/// How many seconds the request may wait for room: `configured`, or less when the hook's
/// `time_left` could not pay for the request's own timeout and the margin after it. A hook cut
/// off by Claude Code lets its command run with no lease, so the wait ends well before that.
pub(super) fn wait_secs(configured: u64, time_left: Duration) -> u64 {
    let spare = time_left.saturating_sub(AUTOMATIC_REQUEST_TIMEOUT + HOOK_MARGIN);
    configured.min(spare.as_secs())
}

/// The heavy command an automatic lease is for.
#[derive(Debug)]
pub(super) struct Call {
    pub holder: Holder,
    pub tool_use_id: String,
    /// The subagent that makes the call; `None` for the session's own turn.
    pub agent_id: Option<String>,
    pub cwd: Option<String>,
    pub class: JobClass,
    pub command: String,
}

/// Asks allotd, within one request that waits up to `wait_secs` for room, for an automatic lease
/// for `call`.
///
/// # Errors
///
/// Fails when allotd does not answer, or answers with something other than an error status;
/// whatever it did with the request, it ends the lease of a hook that stopped listening.
pub(super) fn take<D: HookDaemon>(
    daemon: &D,
    call: Call,
    wait_secs: u64,
) -> allot_client::Result<Taken> {
    let session = call.holder.session.clone();
    let (command, class) = (call.command.clone(), call.class);
    let request = AcquireRequest {
        holder: call.holder,
        profile: ProfileSpec::Class(call.class),
        min_cores: None,
        min_ram_mb: None,
        kind: LeaseKind::Normal,
        label: call.command,
        cwd: call.cwd,
        wait_timeout_secs: wait_secs,
        automatic: Some(AutomaticCall {
            agent_id: call.agent_id.clone(),
            ..AutomaticCall::new(&call.tool_use_id)
        }),
    };
    let (lease, verdict) = match daemon.acquire(&request) {
        Ok(answer) => (answer.lease, answer.verdict),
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
    if tied {
        match lease.state {
            LeaseState::Active => return Ok(Taken::Active),
            // allotd keeps the place for the call that claims the lease.
            LeaseState::Queued => {
                return Ok(Taken::Blocked(handed_over(
                    &lease, &verdict, &command, class,
                )));
            }
            _ if lease.end_cause == Some(EndCause::Removed) => {
                return Ok(Taken::Blocked(removed(&command)));
            }
            _ => {}
        }
    }
    if matches!(lease.state, LeaseState::Queued | LeaseState::Active) {
        // A failed release leaves a request that expires unheard, or a lease the idle release
        // ends; either way the command is denied.
        let _ = daemon.release(lease.id, &session);
    }
    Ok(Taken::Declined)
}

/// What Claude is told when the hook stopped waiting and `lease`, still queued, keeps its place
/// for the call that runs `command` again: what it waits for, how long that may take, and what to
/// do.
fn handed_over(lease: &Lease, verdict: &Verdict, command: &str, class: JobClass) -> String {
    let (id, name) = (lease.id.0, class.as_str());
    let mut reason = format!(
        "Blocked by {MCP_SERVER}: `{command}` is {name} work and there is no room for it yet. \
         {MCP_SERVER} asked for lease {id} for it, and the lease keeps its place in the queue."
    );
    for line in &verdict.reasons {
        // Writing to a String cannot fail.
        let _ = write!(reason, " {}", sentence(line));
    }
    if let Some(secs) = verdict.wait_estimate_secs.filter(|&secs| secs > 0) {
        let _ = write!(reason, " Estimated wait: about {}.", duration(secs));
    }
    let _ = write!(
        reason,
        " Tell the user in one line what the command waits for. Then call acquire_lease from the \
         {MCP_SERVER} MCP server with only lease_id {id}, and run the command again once it is \
         active: that run takes the lease over. {MCP_SERVER} ends the lease when the command \
         ends, so do not call release_lease for it, and do not acquire another lease for the \
         command."
    );
    reason
}

/// What Claude is told when the user took the request for `command` out of the queue.
fn removed(command: &str) -> String {
    format!(
        "Blocked by {MCP_SERVER}: the user removed the request for `{command}` from the queue in \
         {MCP_SERVER}. Do not run the command or ask for a lease for it again; tell the user in \
         one line that it was cancelled."
    )
}

/// `text` as a sentence, with a full stop.
fn sentence(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

/// `secs` as seconds, or as minutes from a minute on.
fn duration(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else {
        format!("{} min", secs.div_ceil(60))
    }
}

/// Whether `lease` is an automatic lease whose call was blocked and that no call has claimed: it
/// is active, and a lease taken for a running call is bound to that call from its grant on.
pub(super) fn claimable(lease: &Lease) -> bool {
    lease.automatic.is_some()
        && lease.state == LeaseState::Active
        && lease.kind == LeaseKind::Normal
        && lease.bindings.is_empty()
}

/// Whether `lease` is an automatic lease taken for a call of `agent` (`None`: the session's own
/// turn). allotd keeps the agent of the call a lease was taken for, also after a rerun claimed
/// it, so this is the one test of whose lease it is.
pub(super) fn is_of_agent(lease: &Lease, agent: Option<&str>) -> bool {
    lease
        .automatic
        .as_ref()
        .is_some_and(|call| call.agent_id.as_deref() == agent)
}

/// Whether `agent` holds a lease that waits for its call to run again: queued, or granted and
/// not claimed yet. Neither moves before the agent's reply ends.
pub(super) fn unclaimed(leases: &[Lease], agent: Option<&str>) -> bool {
    leases.iter().any(|lease| {
        is_of_agent(lease, agent)
            && (claimable(lease)
                || (lease.state == LeaseState::Queued && lease.kind == LeaseKind::Normal))
    })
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
    fn test_wait_secs_stays_inside_what_is_left_of_the_hooks_timeout() {
        let secs = Duration::from_secs;
        // Registered with 330 s: the setting rules.
        assert_eq!(wait_secs(60, secs(330)), 60);
        assert_eq!(wait_secs(120, secs(330)), 120);
        // An older registration's 10 s pays for the request's timeout and the margin first.
        assert_eq!(wait_secs(60, secs(10)), 5);
        assert_eq!(wait_secs(60, Duration::from_millis(9_900)), 4);
        assert_eq!(wait_secs(3, secs(10)), 3);
        // Nothing left: no wait, and the request is still made.
        assert_eq!(wait_secs(60, secs(5)), 0);
        assert_eq!(wait_secs(60, Duration::ZERO), 0);
        assert_eq!(wait_secs(0, secs(330)), 0);
    }

    #[test]
    fn test_the_wait_and_the_requests_own_timeout_end_before_the_hook_does() {
        for time_left in [10, 15, 330] {
            let left = Duration::from_secs(time_left);
            let wait = Duration::from_secs(wait_secs(120, left));
            assert!(
                wait + AUTOMATIC_REQUEST_TIMEOUT + HOOK_MARGIN <= left,
                "{time_left}"
            );
        }
    }

    #[test]
    fn test_claimable_is_a_granted_automatic_lease_no_call_is_bound_to() {
        let blocked = Lease {
            automatic: Some(AutomaticCall::new("toolu_blocked")),
            state: LeaseState::Active,
            ..allot_lease()
        };
        assert!(claimable(&blocked));
        let bound = Lease {
            bindings: vec![allot_shared::types::LeaseBinding::of_call(
                "toolu_blocked",
                1,
            )],
            ..blocked.clone()
        };
        assert!(!claimable(&bound), "a running call's own lease");
        let queued = Lease {
            state: LeaseState::Queued,
            ..blocked.clone()
        };
        assert!(!claimable(&queued));
        let explicit = Lease {
            automatic: None,
            ..blocked
        };
        assert!(!claimable(&explicit));
    }

    fn allot_lease() -> Lease {
        super::super::test_support::lease(1, LeaseState::Active, super::super::test_support::cpu())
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
