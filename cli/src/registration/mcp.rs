//! Registers the MCP server through Claude Code's own `claude mcp` commands rather than by
//! editing `~/.claude.json`, which running sessions rewrite all the time. Its [`claude`] runs
//! the `claude plugin` commands too.

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::Path,
    process::{Command, Output, Stdio},
};

use anyhow::{Context, bail};

use super::MCP_NAME;

/// Overrides the `claude` command, for an install that is not on `PATH`.
pub(super) const CLAUDE_VAR: &str = "ALLOT_CLAUDE";

/// `claude mcp add` at user scope for `exe`; with `replace`, the entry of the same name (which
/// runs another exe) is removed first. Returns false when `claude` cannot be found.
///
/// # Errors
///
/// Fails when a command fails.
pub(super) fn add(exe: &Path, replace: bool) -> anyhow::Result<bool> {
    if replace && !remove(MCP_NAME)? {
        return Ok(false);
    }
    claude(
        &[
            "mcp".as_ref(),
            "add".as_ref(),
            "--scope".as_ref(),
            "user".as_ref(),
            MCP_NAME.as_ref(),
            "--".as_ref(),
            exe.as_os_str(),
        ],
        None,
    )
}

/// `claude mcp remove` at user scope for the server called `name`. Returns false when `claude`
/// cannot be found.
///
/// # Errors
///
/// Fails when the command fails.
pub(super) fn remove(name: &str) -> anyhow::Result<bool> {
    claude(
        &[
            "mcp".as_ref(),
            "remove".as_ref(),
            "--scope".as_ref(),
            "user".as_ref(),
            name.as_ref(),
        ],
        None,
    )
}

/// Runs `claude` with `args` and `input` on stdin: the native install (`claude.exe`), then the
/// npm one (`claude.cmd`), unless [`CLAUDE_VAR`] names one. Returns false when none is found.
///
/// # Errors
///
/// Fails when the command cannot run or exits with an error.
pub(super) fn claude(args: &[&OsStr], input: Option<&str>) -> anyhow::Result<bool> {
    Ok(claude_output(args, input)?.is_some())
}

/// What `claude --version` prints, such as `2.1.353 (Claude Code)`; `None` when `claude` cannot
/// be found, cannot run or prints nothing.
pub(super) fn claude_version() -> Option<String> {
    let output = claude_output(&["--version".as_ref()], None).ok()??;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// [`claude`], with what the command printed; `None` when none is found.
fn claude_output(args: &[&OsStr], input: Option<&str>) -> anyhow::Result<Option<Output>> {
    let programs: Vec<OsString> = match env::var_os(CLAUDE_VAR) {
        Some(program) => vec![program],
        None => vec!["claude".into(), "claude.cmd".into()],
    };
    let shown = args
        .iter()
        .map(|arg| arg.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    for program in programs {
        let output = match run(&program, args, input) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result.with_context(|| format!("running claude {shown}"))?,
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let reason = if stderr.trim().is_empty() {
                stdout
            } else {
                stderr
            };
            bail!("claude {shown} failed: {}", reason.trim());
        }
        return Ok(Some(output));
    }
    Ok(None)
}

/// `program` with `args`, writing `input` to its stdin (closed at once without one), and its
/// output once it exits. A program that exits before reading its input breaks the pipe; its
/// exit status then tells what happened.
fn run(program: &OsStr, args: &[&OsStr], input: Option<&str>) -> io::Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take())
        && let Err(error) = stdin.write_all(input.as_bytes())
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(error);
    }
    child.wait_with_output()
}
