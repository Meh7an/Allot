//! `allot hook prompt`: the UserPromptSubmit hook. Tells Claude, once, the notices its session
//! has not heard yet, with the user's next message or with the turn that a finished background
//! command starts, so a session that runs no Bash or PowerShell call still hears them.
//!
//! The hook says nothing when allotd is unavailable: it runs before every turn.

use std::process::ExitCode;

use allot_shared::types::SessionKey;
use serde::Deserialize;

use super::{HookDaemon, Outcome, connect, emit, notice, post_tool::skipped, read_stdin, setup};

const EVENT: &str = "UserPromptSubmit";

/// The fields of the UserPromptSubmit payload the hook reads.
#[derive(Debug, Deserialize)]
struct PromptInput {
    session_id: String,
    hook_event_name: String,
}

/// Runs the hook on the payload from stdin.
pub fn prompt() -> ExitCode {
    let stdin = match read_stdin() {
        Ok(stdin) => stdin,
        Err(error) => {
            return emit(&skipped(format_args!(
                "cannot read the hook input: {error}"
            )));
        }
    };
    let outcome = match setup() {
        Ok((paths, config)) => respond(&stdin, || connect(&paths, &config)),
        Err(error) => skipped(format_args!("cannot load the configuration: {error}")),
    };
    emit(&outcome)
}

/// What to tell Claude before the turn. `connect` is only called for UserPromptSubmit.
fn respond<D: HookDaemon>(
    stdin: &str,
    connect: impl FnOnce() -> allot_client::Result<D>,
) -> Outcome {
    let input: PromptInput = match serde_json::from_str(stdin) {
        Ok(input) => input,
        Err(error) => return skipped(format_args!("unexpected hook input: {error}")),
    };
    if input.hook_event_name != EVENT {
        return Outcome::Pass;
    }
    let Ok(daemon) = connect() else {
        return Outcome::Pass;
    };
    match notice::deliver(&daemon, &SessionKey(input.session_id), None, false) {
        Some(context) => Outcome::Context {
            event: EVENT,
            context,
        },
        None => Outcome::Pass,
    }
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{EndCause, NoticeId};

    use super::*;
    use crate::hook::test_support::{
        FIXTURE_SESSION, FakeDaemon, never, notice, unleased_notice, unreachable,
    };

    fn payload(event: &str) -> String {
        serde_json::json!({
            "session_id": FIXTURE_SESSION,
            "transcript_path": "C:/Users/me/.claude/projects/p/s.jsonl",
            "cwd": "C:/Users/me/p",
            "hook_event_name": event,
            "prompt": "<task-notification>done</task-notification>",
        })
        .to_string()
    }

    #[test]
    fn test_prompt_delivers_every_kind_once() {
        let daemon = FakeDaemon {
            notices: vec![
                notice(42, EndCause::Killed, None),
                unleased_notice(43, true),
            ],
            ..FakeDaemon::default()
        };
        let Outcome::Context { event, context } = respond(&payload(EVENT), || Ok(&daemon)) else {
            panic!("expected context");
        };
        assert_eq!(event, EVENT);
        assert_eq!(context.lines().count(), 2, "{context}");
        assert!(context.contains("lease 42"), "{context}");
        assert!(context.contains("no active lease"), "{context}");
        assert_eq!(daemon.delivered(), [NoticeId(42), NoticeId(43)]);
        assert_eq!(respond(&payload(EVENT), || Ok(&daemon)), Outcome::Pass);
    }

    #[test]
    fn test_prompt_with_nothing_to_tell_passes() {
        assert_eq!(
            respond(&payload(EVENT), || Ok(FakeDaemon::default())),
            Outcome::Pass
        );
    }

    #[test]
    fn test_prompt_with_allotd_down_passes_silently() {
        assert_eq!(respond(&payload(EVENT), unreachable), Outcome::Pass);
    }

    #[test]
    fn test_prompt_ignores_other_events_without_asking_allotd() {
        assert_eq!(respond(&payload("Stop"), never), Outcome::Pass);
    }

    #[test]
    fn test_prompt_with_unexpected_input_warns() {
        assert!(matches!(respond("{}", never), Outcome::Warn(_)));
    }

    #[test]
    fn test_prompt_renders_user_prompt_submit_context() {
        let outcome = Outcome::Context {
            event: EVENT,
            context: "told".into(),
        };
        let json: serde_json::Value =
            serde_json::from_str(&super::super::render(&outcome).unwrap()).unwrap();
        assert_eq!(json["hookSpecificOutput"]["hookEventName"], EVENT);
        assert_eq!(json["hookSpecificOutput"]["additionalContext"], "told");
    }
}
