//! `allot hook session-start`: the plugin's SessionStart hook. A plugin cannot carry a
//! CLAUDE.md, so the hook prints the rule, and Claude Code adds what a SessionStart hook prints
//! to the session's context. The rule is the one this allot embeds, so it always matches the
//! installed version.

use std::{
    io::{self, Write},
    process::ExitCode,
};

use crate::plugin::RULE;

/// Prints the rule. The payload on stdin is not needed. A failed write is ignored: the hook
/// must never block the session.
pub fn session_start() -> ExitCode {
    let _ = io::stdout().lock().write_all(RULE.as_bytes());
    ExitCode::SUCCESS
}
