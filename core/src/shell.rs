//! Recognising the shells Claude Code starts for its Bash and PowerShell calls.
//!
//! Every hook, MCP server and command of a session is a direct child of its `claude.exe`, and
//! only the command line tells them apart: each shell that runs a command carries one of three
//! marks, which no hook carries. The marks are internals of Claude Code, seen on 2.1.345 on
//! Windows, so a shell without one is unknown, never "not a command".

/// How Claude Code started a shell for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandShell {
    /// Started for a command that was ready, so it is no older than the command.
    Fresh,
    /// Started ahead of a command, which it is handed later: it runs one once it
    /// [starts something](crate::work::started_at).
    Waiting,
}

/// In the command line of a Bash shell started while the call was still being written.
const WAITING_MARK: &str = "__CLAUDE_MARK_PATH";

/// In the command lines of a Bash shell that loads the session's saved environment, and of the
/// `cmd.exe` that starts PowerShell.
const FRESH_MARKS: [&str; 2] = [
    "shell-snapshots/snapshot-",
    "CLAUDE_CODE_SHELL_LAUNCHER_SCRIPT",
];

impl CommandShell {
    /// The kind of shell a process with the command line `args` is, or `None` when it carries
    /// no mark.
    pub fn of<S: AsRef<str>>(args: &[S]) -> Option<Self> {
        let carries = |mark: &str| {
            args.iter()
                .any(|arg| arg.as_ref().replace('\\', "/").contains(mark))
        };
        if carries(WAITING_MARK) {
            Some(Self::Waiting)
        } else if FRESH_MARKS.into_iter().any(carries) {
            Some(Self::Fresh)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_of_knows_the_three_shells_of_a_command() {
        let fresh = [
            "C:\\Program Files\\Git\\bin\\bash.exe",
            "-c",
            "source /c/Users/a/.claude/shell-snapshots/snapshot-bash-17.sh && eval 'cargo build'",
        ];
        assert_eq!(CommandShell::of(&fresh), Some(CommandShell::Fresh));
        let native = [
            "bash",
            "-c",
            "source 'C:\\Users\\a\\.claude\\shell-snapshots\\snapshot-bash-17.sh'",
        ];
        assert_eq!(CommandShell::of(&native), Some(CommandShell::Fresh));
        let waiting = [
            "bash.exe",
            "-c",
            "(( BASH_VERSINFO[0] > 4 )); : > \"$__CLAUDE_MARK_PATH\"; read -r line",
        ];
        assert_eq!(CommandShell::of(&waiting), Some(CommandShell::Waiting));
        let powershell = [
            "cmd.exe",
            "/d",
            "/s",
            "/c",
            "pwsh.exe -Command & $env:CLAUDE_CODE_SHELL_LAUNCHER_SCRIPT",
        ];
        assert_eq!(CommandShell::of(&powershell), Some(CommandShell::Fresh));
    }

    #[test]
    fn test_of_knows_no_hook_and_no_unreadable_command_line() {
        let hook = ["bash.exe", "-c", "python hook.py pre-tool"];
        assert_eq!(CommandShell::of(&hook), None);
        assert_eq!(CommandShell::of(&["allot.exe", "hook", "pre-tool"]), None);
        assert_eq!(CommandShell::of::<&str>(&[]), None);
    }
}
