//! The end signals of automatic leases, which `allot hook prompt` sends for the events other
//! than UserPromptSubmit: PostToolBatch and PermissionDenied (a call that never started),
//! Interrupt (the session's own turn is over) and Stop and SubagentStop (a turn is over, with the
//! background tasks still running). They tell allotd what only a hook knows, so it can end the
//! leases whose commands will never run; allotd decides what each signal ends.
//!
//! They are registered under `prompt` on purpose: an `allot` from before them ignores every event
//! but UserPromptSubmit there, with no output, while an unknown subcommand would make it warn on
//! every event. Interrupt is answered but not registered yet: Claude Code older than 2.1.335 does
//! not know it, and may open a dialog at start over a file that names it.
//!
//! The hooks fire on every turn, with the setting off too, so with it off they read the
//! configuration and stop. With it on they never fail: a signal allotd does not take (an older
//! allotd answers 404) or cannot be sent is dropped, and allotd's own limits end the lease.

use allot_shared::{
    api::{CallNotStartedRequest, StopRequest},
    config::Config,
    types::{Lease, LeaseState, SessionKey},
};
use serde::Deserialize;

use super::{HookDaemon, Outcome, reported_call, shell};

const POST_TOOL_BATCH: &str = "PostToolBatch";
const PERMISSION_DENIED: &str = "PermissionDenied";
const INTERRUPT: &str = "Interrupt";
const STOP: &str = "Stop";
const SUBAGENT_STOP: &str = "SubagentStop";

/// Whether `event` is one of the end signals.
pub(super) fn handles(event: &str) -> bool {
    matches!(
        event,
        POST_TOOL_BATCH | PERMISSION_DENIED | INTERRUPT | STOP | SUBAGENT_STOP
    )
}

/// The fields of the five payloads the hook reads; each event sends some.
#[derive(Debug, Deserialize)]
struct Signal {
    session_id: String,
    /// The subagent a SubagentStop is for; also on the events of a subagent's own calls.
    #[serde(default)]
    agent_id: Option<String>,
    /// PermissionDenied: the call and its tool.
    #[serde(default)]
    tool_use_id: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
    /// PostToolBatch: every call of the batch.
    #[serde(default)]
    tool_calls: Vec<BatchCall>,
    /// Stop and SubagentStop: the background tasks still running; absent from a Claude Code that
    /// does not report them.
    #[serde(default)]
    background_tasks: Option<Vec<Task>>,
}

#[derive(Debug, Deserialize)]
struct BatchCall {
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    tool_use_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Task {
    #[serde(default)]
    id: String,
}

/// Sends the signal of `event` to allotd, and says nothing to Claude. `connect` is called only
/// when there is something to send, and never with the setting off.
pub(super) fn respond<D: HookDaemon>(
    event: &str,
    stdin: &str,
    config: &Config,
    connect: impl FnOnce() -> allot_client::Result<D>,
) -> Outcome {
    if !config.hook.automatic_leases {
        return Outcome::Pass;
    }
    // A payload this hook does not understand is no reason to bother the user: allotd's own
    // limits end the lease.
    let Ok(signal) = serde_json::from_str::<Signal>(stdin) else {
        return Outcome::Pass;
    };
    let session = SessionKey(signal.session_id.clone());
    match event {
        POST_TOOL_BATCH => batch(&session, &signal, connect),
        PERMISSION_DENIED => denied(&session, &signal, connect),
        INTERRUPT => send_not_started(&session, None, connect),
        STOP => stopped(&session, None, &signal, connect),
        SUBAGENT_STOP => {
            let agent = reported_call(signal.agent_id.clone());
            // A subagent that names no ID cannot be told from the session's own turn.
            if agent.is_some() {
                stopped(&session, agent, &signal, connect);
            }
        }
        _ => {}
    }
    Outcome::Pass
}

/// A batch of calls is over: a command that never started, because its permission was denied or
/// another hook blocked it, has no PostToolUse. Asks allotd about the calls whose automatic lease
/// is still held for a running call, and skips the leases that wait for a rerun or were left
/// running in the background.
fn batch<D: HookDaemon>(
    session: &SessionKey,
    signal: &Signal,
    connect: impl FnOnce() -> allot_client::Result<D>,
) {
    let calls: Vec<&str> = signal
        .tool_calls
        .iter()
        .filter(|call| {
            call.tool_name
                .as_deref()
                .is_none_or(|name| shell(name).is_some())
        })
        .filter_map(|call| call.tool_use_id.as_deref())
        .filter(|id| !id.trim().is_empty())
        .collect();
    if calls.is_empty() {
        return;
    }
    let Ok(daemon) = connect() else {
        return;
    };
    let Ok(leases) = daemon.leases(session) else {
        return;
    };
    for lease in leases.iter().filter(|lease| started_for(lease, &calls)) {
        if let Some(call) = &lease.automatic {
            send(&daemon, session, Some(call.tool_use_id.clone()));
        }
    }
}

/// Whether `lease` was taken for one of `calls`, is held for it while it runs, and is not one
/// that waits for a rerun (queued, or granted with no call bound) or that runs in the background.
fn started_for(lease: &Lease, calls: &[&str]) -> bool {
    lease.state == LeaseState::Active
        && !lease.bindings.is_empty()
        && lease.automatic.as_ref().is_some_and(|call| {
            call.background_task_id.is_none() && calls.contains(&call.tool_use_id.as_str())
        })
}

/// Auto mode denied a call: its command never starts.
fn denied<D: HookDaemon>(
    session: &SessionKey,
    signal: &Signal,
    connect: impl FnOnce() -> allot_client::Result<D>,
) {
    if signal
        .tool_name
        .as_deref()
        .is_some_and(|name| shell(name).is_none())
    {
        return;
    }
    if let Some(call) = reported_call(signal.tool_use_id.clone()) {
        send_not_started(session, Some(call), connect);
    }
}

fn send_not_started<D: HookDaemon>(
    session: &SessionKey,
    tool_use_id: Option<String>,
    connect: impl FnOnce() -> allot_client::Result<D>,
) {
    if let Ok(daemon) = connect() {
        send(&daemon, session, tool_use_id);
    }
}

fn send<D: HookDaemon>(daemon: &D, session: &SessionKey, tool_use_id: Option<String>) {
    // A failed signal only leaves the lease to allotd's own limits; an older allotd answers 404.
    let _ = daemon.not_started(&CallNotStartedRequest {
        session: session.clone(),
        tool_use_id,
    });
}

/// A turn of the session (`agent` is `None`) or of one subagent ended. Without the list of
/// background tasks allotd could end a lease whose command still runs, so nothing is sent.
fn stopped<D: HookDaemon>(
    session: &SessionKey,
    agent: Option<String>,
    signal: &Signal,
    connect: impl FnOnce() -> allot_client::Result<D>,
) {
    let Some(tasks) = &signal.background_tasks else {
        return;
    };
    let background_task_ids = tasks
        .iter()
        .map(|task| task.id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let Ok(daemon) = connect() else {
        return;
    };
    let _ = daemon.stopped(&StopRequest {
        session: session.clone(),
        agent_id: agent,
        background_task_ids,
    });
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{AutomaticCall, LeaseBinding};
    use serde_json::json;

    use super::*;
    use crate::hook::test_support::{FIXTURE_SESSION, FakeDaemon, cpu, lease, never, unreachable};

    fn on() -> Config {
        let mut config = Config::default();
        config.hook.automatic_leases = true;
        config
    }

    fn running(id: i64, call: &str) -> Lease {
        Lease {
            automatic: Some(AutomaticCall::new(call)),
            bindings: vec![LeaseBinding::of_call(call, 1)],
            ..lease(id, LeaseState::Active, cpu())
        }
    }

    fn run(event: &str, payload: serde_json::Value, daemon: &FakeDaemon, config: &Config) {
        let mut payload = payload;
        payload["session_id"] = FIXTURE_SESSION.into();
        payload["hook_event_name"] = event.into();
        let outcome = respond(event, &payload.to_string(), config, || Ok(daemon));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_the_events_it_handles() {
        for event in [
            POST_TOOL_BATCH,
            PERMISSION_DENIED,
            INTERRUPT,
            STOP,
            SUBAGENT_STOP,
        ] {
            assert!(handles(event), "{event}");
        }
        assert!(!handles("UserPromptSubmit"));
        assert!(!handles("PostToolUse"));
    }

    #[test]
    fn test_with_the_setting_off_nothing_is_read_or_sent() {
        for event in [
            POST_TOOL_BATCH,
            PERMISSION_DENIED,
            INTERRUPT,
            STOP,
            SUBAGENT_STOP,
        ] {
            let payload = json!({
                "tool_use_id": "toolu_1", "agent_id": "a1", "background_tasks": [],
                "tool_calls": [{"tool_name": "Bash", "tool_use_id": "toolu_1"}],
            });
            let mut payload = payload;
            payload["session_id"] = FIXTURE_SESSION.into();
            let outcome = respond(event, &payload.to_string(), &Config::default(), never);
            assert_eq!(outcome, Outcome::Pass, "{event}");
        }
    }

    #[test]
    fn test_a_batch_ends_calls_that_hold_a_lease_and_skips_the_rest() {
        let daemon = FakeDaemon {
            leases: vec![
                running(1, "toolu_denied"),
                // Waits for its rerun: granted, no call bound.
                Lease {
                    automatic: Some(AutomaticCall::new("toolu_blocked")),
                    ..lease(2, LeaseState::Active, cpu())
                },
                // Handed over, still queued.
                Lease {
                    automatic: Some(AutomaticCall::new("toolu_queued")),
                    ..lease(3, LeaseState::Queued, cpu())
                },
                // Left running in the background.
                Lease {
                    automatic: Some(AutomaticCall {
                        background_task_id: Some("bash_1".into()),
                        ..AutomaticCall::new("toolu_bg")
                    }),
                    ..running(4, "toolu_bg")
                },
                // Another batch's call.
                running(5, "toolu_other"),
                // Not automatic.
                lease(6, LeaseState::Active, cpu()),
            ],
            ..FakeDaemon::default()
        };
        let calls = ["toolu_denied", "toolu_blocked", "toolu_queued", "toolu_bg"]
            .map(|id| json!({"tool_name": "Bash", "tool_use_id": id, "tool_input": {}}));
        run(
            POST_TOOL_BATCH,
            json!({ "tool_calls": calls }),
            &daemon,
            &on(),
        );
        let sent = daemon.not_starts();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].tool_use_id.as_deref(), Some("toolu_denied"));
        assert_eq!(sent[0].session.0, FIXTURE_SESSION);
    }

    #[test]
    fn test_a_batch_without_shell_calls_never_reaches_allotd() {
        let payload = json!({ "tool_calls": [
            {"tool_name": "Read", "tool_use_id": "toolu_1"},
            {"tool_name": "Bash", "tool_use_id": " "},
            {"tool_name": "Bash"},
        ] });
        let mut payload = payload;
        payload["session_id"] = FIXTURE_SESSION.into();
        let outcome = respond(POST_TOOL_BATCH, &payload.to_string(), &on(), never);
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_a_denial_names_its_call() {
        let daemon = FakeDaemon::default();
        run(
            PERMISSION_DENIED,
            json!({"tool_name": "Bash", "tool_use_id": "toolu_9"}),
            &daemon,
            &on(),
        );
        let sent = daemon.not_starts();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].tool_use_id.as_deref(), Some("toolu_9"));
        // Another tool, or no call: nothing to tell.
        let quiet = FakeDaemon::default();
        run(
            PERMISSION_DENIED,
            json!({"tool_name": "Edit", "tool_use_id": "toolu_9"}),
            &quiet,
            &on(),
        );
        run(
            PERMISSION_DENIED,
            json!({"tool_name": "Bash"}),
            &quiet,
            &on(),
        );
        assert!(quiet.not_starts().is_empty());
    }

    #[test]
    fn test_an_interrupt_names_no_call() {
        let daemon = FakeDaemon::default();
        run(
            INTERRUPT,
            json!({"source": "user", "reason": "stop"}),
            &daemon,
            &on(),
        );
        let sent = daemon.not_starts();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].tool_use_id, None);
    }

    #[test]
    fn test_stop_sends_every_running_task_and_no_agent() {
        let daemon = FakeDaemon::default();
        let tasks = json!([{"id": "bash_7", "type": "shell"}, {"id": " "}, {"id": "bash_8"}]);
        run(
            STOP,
            json!({"background_tasks": tasks, "agent_id": "ignored"}),
            &daemon,
            &on(),
        );
        let sent = daemon.stops();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].agent_id, None);
        assert_eq!(sent[0].background_task_ids, ["bash_7", "bash_8"]);
        // An empty list is sent: nothing runs.
        run(STOP, json!({"background_tasks": []}), &daemon, &on());
        assert_eq!(daemon.stops()[1].background_task_ids, Vec::<String>::new());
    }

    #[test]
    fn test_a_stop_without_the_task_list_sends_nothing() {
        let payload = json!({"session_id": FIXTURE_SESSION, "agent_id": "a1"});
        for event in [STOP, SUBAGENT_STOP] {
            let outcome = respond(event, &payload.to_string(), &on(), never);
            assert_eq!(outcome, Outcome::Pass, "{event}");
        }
    }

    #[test]
    fn test_a_subagent_stop_names_its_agent() {
        let daemon = FakeDaemon::default();
        run(
            SUBAGENT_STOP,
            json!({"agent_id": "a1", "background_tasks": [{"id": "bash_2"}]}),
            &daemon,
            &on(),
        );
        let sent = daemon.stops();
        assert_eq!(sent[0].agent_id.as_deref(), Some("a1"));
        assert_eq!(sent[0].background_task_ids, ["bash_2"]);
        // No agent: it cannot be told from the session's own turn.
        let payload = json!({"session_id": FIXTURE_SESSION, "background_tasks": []});
        let outcome = respond(SUBAGENT_STOP, &payload.to_string(), &on(), never);
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_allotd_down_or_an_odd_payload_stays_silent() {
        let payload = json!({"session_id": FIXTURE_SESSION, "background_tasks": []});
        for event in [STOP, INTERRUPT] {
            let outcome = respond(event, &payload.to_string(), &on(), unreachable);
            assert_eq!(outcome, Outcome::Pass, "{event}");
        }
        for text in ["{", "[]", r#"{"tool_calls": 3, "session_id": "s"}"#] {
            assert_eq!(respond(STOP, text, &on(), never), Outcome::Pass, "{text}");
        }
    }
}
