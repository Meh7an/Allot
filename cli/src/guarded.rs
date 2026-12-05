//! `allot guard --lease N -- <command>`: runs a command only while lease N of the calling
//! Claude session is active, and binds it to that lease, so a script that launches jobs itself
//! stops launching once its lease ends and a kill of the lease stops what it launched.
//!
//! The guard finds its session in the environment Claude Code gives every Bash and PowerShell
//! call, which reaches every process below it, even where the process tree is cut (an msys
//! `bash script.sh` on Windows, `nohup`, `setsid`). Outside that environment it falls back to
//! its nearest `claude` ancestor. It reports its own process as the command's root and starts
//! the command as its child, never asking to leave a job, then waits and passes on how the
//! command ended.

use std::{
    ffi::OsString,
    io,
    process::{Command, ExitStatus},
};

use allot_client::{BlockingClient, ClientError};
use allot_core::ancestry::ProcessNode;
use allot_shared::{
    api::GuardRequest,
    platform::SESSION_ROOTS,
    types::{BoundProcess, LeaseId, SessionKey},
};
use anyhow::{Context, anyhow};

/// Exit code when the guard refuses or fails before the command runs, as `env` and `timeout`
/// use it.
pub(crate) const GUARD_FAILED: i32 = 125;
/// Exit code when the command exists but cannot be started.
const CANNOT_RUN: i32 = 126;
/// Exit code when the command is not found.
const NOT_FOUND: i32 = 127;

/// The session ID Claude Code sets for its hooks, tools and MCP servers.
const SESSION_ID_VAR: &str = "CLAUDE_CODE_SESSION_ID";
/// The PID of the Claude Code process, which Claude Code sets for its hooks and tools.
const CLAUDE_PID_VAR: &str = "CLAUDE_PID";

/// Who calls the guard: the session, the holder's PID, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Caller {
    session: Option<SessionKey>,
    holder_pid: Option<u32>,
}

/// The one daemon call the guard makes, behind a trait so tests can use a fake.
trait GuardDaemon {
    /// See [`BlockingClient::guard`].
    fn guard(&self, id: LeaseId, request: &GuardRequest) -> allot_client::Result<()>;
}

impl GuardDaemon for BlockingClient {
    fn guard(&self, id: LeaseId, request: &GuardRequest) -> allot_client::Result<()> {
        BlockingClient::guard(self, id, request)
    }
}

/// Runs `command` under lease `lease` and returns the exit code to leave with: the command's,
/// or [`GUARD_FAILED`] without running it when the lease is not an active lease of this
/// session or allotd cannot tell.
pub(crate) fn guard(lease: i64, command: &[OsString]) -> i32 {
    guard_with(LeaseId(lease), command, || {
        let chain = allot_sampler::current_ancestry()?;
        let caller = caller(
            std::env::var(SESSION_ID_VAR).ok(),
            std::env::var(CLAUDE_PID_VAR).ok(),
            &chain,
        )?;
        let own = chain
            .first()
            .context("this process is missing from the process table")?;
        let process = BoundProcess {
            pid: own.pid,
            start_time: own.start_time,
        };
        // A guard never starts allotd: with allotd down no lease is active.
        let daemon = BlockingClient::discover(false)?;
        Ok((caller, process, daemon))
    })
}

fn guard_with<D: GuardDaemon>(
    id: LeaseId,
    command: &[OsString],
    find: impl FnOnce() -> anyhow::Result<(Caller, BoundProcess, D)>,
) -> i32 {
    let shown = shown(command);
    let admitted = find().and_then(|(caller, process, daemon)| {
        let request = GuardRequest {
            process,
            session: caller.session,
            holder_pid: caller.holder_pid,
            command: Some(shown.clone()),
        };
        daemon.guard(id, &request).map_err(refusal)
    });
    match admitted {
        Ok(()) => run(command),
        Err(error) => {
            anstream::eprintln!("allot guard: {error:#}; `{shown}` was not run");
            GUARD_FAILED
        }
    }
}

/// The caller from the session and PID variables, or else from its nearest `claude` ancestor
/// in `chain`, which starts with this process.
fn caller(
    session_var: Option<String>,
    pid_var: Option<String>,
    chain: &[ProcessNode],
) -> anyhow::Result<Caller> {
    let session = session_var
        .filter(|id| !id.trim().is_empty())
        .map(SessionKey);
    let holder_pid = pid_var.and_then(|pid| pid.trim().parse().ok());
    if session.is_some() || holder_pid.is_some() {
        return Ok(Caller {
            session,
            holder_pid,
        });
    }
    let holder = chain
        .iter()
        .skip(1)
        .find(|node| {
            SESSION_ROOTS
                .iter()
                .any(|root| node.name.eq_ignore_ascii_case(root))
        })
        .ok_or_else(|| {
            anyhow!(
                "not inside a Claude Code session: {SESSION_ID_VAR} and {CLAUDE_PID_VAR} are \
                 unset and no Claude Code process is among this process's ancestors"
            )
        })?;
    Ok(Caller {
        session: None,
        holder_pid: Some(holder.pid),
    })
}

/// allotd's own words for a refusal, without the status code.
fn refusal(error: ClientError) -> anyhow::Error {
    match error {
        ClientError::Http { message, .. } => anyhow!(message),
        other => other.into(),
    }
}

/// Runs `command` in the foreground and returns how it ended as an exit code.
fn run(command: &[OsString]) -> i32 {
    let Some((program, args)) = command.split_first() else {
        anstream::eprintln!("allot guard: no command given");
        return GUARD_FAILED;
    };
    match Command::new(program).args(args).status() {
        Ok(status) => exit_code(status),
        Err(error) => {
            anstream::eprintln!("allot guard: cannot run `{}`: {error}", shown(command));
            if error.kind() == io::ErrorKind::NotFound {
                NOT_FOUND
            } else {
                CANNOT_RUN
            }
        }
    }
}

/// The exit code that passes on `status`: its code, or on Unix 128 plus the signal that ended
/// it, as shells report it.
fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(GUARD_FAILED)
}

/// `command` as one line, for messages and the log.
fn shown(command: &[OsString]) -> String {
    command
        .iter()
        .map(|word| word.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs};

    use super::*;
    use crate::test_support::TempDir;

    fn node(pid: u32, name: &str) -> ProcessNode {
        ProcessNode {
            pid,
            parent_pid: None,
            name: name.into(),
            exe: None,
            start_time: 1_793_000_000,
        }
    }

    /// This guard (PID 30) under a cut script (PID 20) under the session's claude (PID 10).
    fn chain() -> Vec<ProcessNode> {
        vec![
            node(30, "allot.exe"),
            node(20, "bash.exe"),
            node(10, SESSION_ROOTS[0]),
        ]
    }

    #[test]
    fn test_caller_comes_from_the_environment_first() {
        let found = caller(Some("3f2a".into()), Some("777".into()), &chain()).unwrap();
        assert_eq!(
            found,
            Caller {
                session: Some(SessionKey("3f2a".into())),
                holder_pid: Some(777),
            }
        );
        let session_only = caller(Some("3f2a".into()), Some("pid".into()), &[]).unwrap();
        assert_eq!(session_only.holder_pid, None);
    }

    #[test]
    fn test_caller_without_the_environment_is_the_nearest_claude_ancestor() {
        let found = caller(Some(" ".into()), None, &chain()).unwrap();
        assert_eq!(
            found,
            Caller {
                session: None,
                holder_pid: Some(10),
            }
        );
        let message = caller(None, None, &chain()[..2]).unwrap_err().to_string();
        assert!(
            message.contains("not inside a Claude Code session"),
            "{message}"
        );
    }

    struct FakeDaemon {
        answer: fn() -> allot_client::Result<()>,
        requests: RefCell<Vec<(LeaseId, GuardRequest)>>,
    }

    impl FakeDaemon {
        fn answering(answer: fn() -> allot_client::Result<()>) -> Self {
            Self {
                answer,
                requests: RefCell::new(Vec::new()),
            }
        }
    }

    impl GuardDaemon for &FakeDaemon {
        fn guard(&self, id: LeaseId, request: &GuardRequest) -> allot_client::Result<()> {
            self.requests.borrow_mut().push((id, request.clone()));
            (self.answer)()
        }
    }

    const PROCESS: BoundProcess = BoundProcess {
        pid: 30,
        start_time: 1_793_000_000,
    };

    fn found<'a>(
        daemon: &'a FakeDaemon,
    ) -> impl FnOnce() -> anyhow::Result<(Caller, BoundProcess, &'a FakeDaemon)> {
        move || {
            let caller = Caller {
                session: Some(SessionKey("s".into())),
                holder_pid: Some(10),
            };
            Ok((caller, PROCESS, daemon))
        }
    }

    /// A command that writes `marker` and exits with `code`.
    fn marking(marker: &std::path::Path, code: i32) -> Vec<OsString> {
        let marker = marker.display();
        // Rust quotes the whole script for cmd, which reads quotes inside it differently.
        let script = if cfg!(windows) {
            format!("echo ran> {marker} & exit /b {code}")
        } else {
            format!("echo ran > '{marker}'; exit {code}")
        };
        let shell = if cfg!(windows) {
            ["cmd", "/c"]
        } else {
            ["sh", "-c"]
        };
        shell
            .into_iter()
            .map(OsString::from)
            .chain([OsString::from(script)])
            .collect()
    }

    #[test]
    fn test_guard_runs_the_command_under_an_active_lease_and_passes_its_exit_code() {
        let dir = TempDir::new();
        let marker = dir.path().join("ran");
        let daemon = FakeDaemon::answering(|| Ok(()));
        let code = guard_with(LeaseId(12), &marking(&marker, 7), found(&daemon));
        assert_eq!(code, 7);
        assert!(marker.exists());
        let requests = daemon.requests.borrow();
        let (id, request) = &requests[0];
        assert_eq!(*id, LeaseId(12));
        assert_eq!(request.process, PROCESS);
        assert_eq!(request.session, Some(SessionKey("s".into())));
        assert_eq!(request.holder_pid, Some(10));
    }

    #[test]
    fn test_guard_refused_by_allotd_does_not_run_the_command() {
        let dir = TempDir::new();
        let marker = dir.path().join("ran");
        let daemon = FakeDaemon::answering(|| {
            Err(ClientError::Http {
                status: 409,
                message: "lease 12 is not active".into(),
            })
        });
        let code = guard_with(LeaseId(12), &marking(&marker, 0), found(&daemon));
        assert_eq!(code, GUARD_FAILED);
        assert!(!marker.exists());
    }

    #[test]
    fn test_guard_outside_a_session_does_not_run_the_command() {
        let dir = TempDir::new();
        let marker = dir.path().join("ran");
        let code = guard_with(LeaseId(12), &marking(&marker, 0), || {
            Err::<(Caller, BoundProcess, &FakeDaemon), _>(anyhow!("not inside a session"))
        });
        assert_eq!(code, GUARD_FAILED);
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn test_run_reports_a_missing_program_as_not_found() {
        let missing = [OsString::from("allot-guard-test-no-such-program")];
        assert_eq!(run(&missing), NOT_FOUND);
    }

    #[test]
    fn test_refusal_keeps_allotds_words() {
        let error = refusal(ClientError::Http {
            status: 403,
            message: "lease 9 is held by another Claude session".into(),
        });
        assert_eq!(
            error.to_string(),
            "lease 9 is held by another Claude session"
        );
    }
}
