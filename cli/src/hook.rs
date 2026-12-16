//! `allot hook ...`: the Claude Code hooks for the Bash and PowerShell tools.
//!
//! `pre-tool` (PreToolUse) denies heavy commands the session holds no covering active lease
//! for, and binds the covering lease to the tool call it lets through so a kill can find the
//! command's processes. Every other command is bound to the session's newest active lease, if
//! it holds one, so the lease is kept while a script it did not recognise runs. What a call runs
//! through `allot guard --lease N` is never denied, since the guard checks lease N itself, and
//! the call is bound to lease N. `post-tool`
//! (PostToolUse and PostToolUseFailure) tells Claude once when the user stopped one of its jobs
//! or removed a queued request, or when the session ran heavy work with no lease, and after a
//! heavy command that its lease is still held. `prompt` (UserPromptSubmit) tells the same
//! notices with the next turn, for a session that runs no Bash or PowerShell call meanwhile.
//!
//! Exit code 2 from a hook blocks the tool call, and clap uses 2 for argument errors, so the
//! hooks always exit 0 and deny only through their JSON output. Light commands are never
//! denied, and wait on allotd for at most [`LIGHT_CONNECT_TIMEOUT`] to connect and
//! [`LIGHT_REQUEST_TIMEOUT`] for each of their two requests.

mod notice;
mod post_tool;
mod prompt;
mod session_start;
#[cfg(test)]
mod test_support;

use std::{
    ffi::OsStr,
    fmt::Write as _,
    io::{self, Read},
    process::ExitCode,
    time::Duration,
};

use allot_client::{BlockingClient, ClientError, ClientOptions};
use allot_core::classifier::{Classification, Classifier, Shell, SimpleCommand, describe_rule};
use allot_shared::{
    api::{BindRequest, CallEndedRequest, LeaseQuery},
    config::Config,
    paths::Paths,
    types::{JobClass, Lease, LeaseId, LeaseKind, LeaseState, NoticeId, SessionKey},
    ui::SessionNotice,
};
use serde::{Deserialize, Serialize};

pub use post_tool::post_tool;
pub use prompt::prompt;
pub use session_start::session_start;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
/// A light command looks up the session's leases, then binds one: at most 150 ms in all.
const LIGHT_CONNECT_TIMEOUT: Duration = Duration::from_millis(50);
const LIGHT_REQUEST_TIMEOUT: Duration = Duration::from_millis(75);
const MCP_SERVER: &str = "allot";

/// The fields of the PreToolUse payload the hook reads; the rest are ignored.
#[derive(Debug, Deserialize)]
struct HookInput {
    session_id: String,
    tool_name: String,
    #[serde(default)]
    tool_input: ToolInput,
    #[serde(default)]
    tool_use_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ToolInput {
    command: Option<String>,
    /// Set when the command keeps running after the call returns; `post-tool` reads it.
    #[serde(default)]
    run_in_background: Option<bool>,
}

/// How long `pre-tool` may wait on allotd for one command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Budget {
    /// A heavy command, which may be denied, so it waits for the lease check.
    Heavy,
    /// Any other command, which allotd must never slow down noticeably.
    Light,
}

/// What a hook tells Claude Code.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// No output: the normal permission flow decides.
    Pass,
    /// Like [`Outcome::Pass`], and Claude is told `context` with the result of hook event
    /// `event`.
    Context {
        event: &'static str,
        context: String,
    },
    /// Like [`Outcome::Pass`], and the user is shown why the check was skipped.
    Warn(String),
    /// The call is blocked; the reason goes to Claude.
    Deny(String),
    /// The user is asked to allow the call; the reason goes to the user.
    Ask(String),
}

/// An `allot` command an agent may run only with the user's yes: it can end a job of another
/// Claude session, or stop allotd for every session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserControl {
    Kill,
    Remove,
    DaemonStop,
}

/// `allot`'s subcommands, so the value of a flag before one is not read as the subcommand.
const SUBCOMMANDS: &[&str] = &[
    "status",
    "leases",
    "kill",
    "remove",
    "classes",
    "history",
    "daemon",
    "doctor",
    "completions",
    "man",
    "install",
    "uninstall",
    "hook",
    "guard",
];

/// Words that run the command after them, as in `sudo allot kill 3`.
const WRAPPERS: &[&str] = &["sudo", "env", "nohup", "time", "nice", "&"];

impl UserControl {
    /// The control that `command`, one simple command's words joined by spaces, runs, also
    /// through `allot guard`.
    fn of(command: &str) -> Option<Self> {
        let mut words = command
            .split_whitespace()
            .skip_while(|word| WRAPPERS.contains(word) || word.contains('='));
        if !is_allot(words.next()?) {
            return None;
        }
        let words: Vec<&str> = words.collect();
        let mut positional = words
            .iter()
            .filter(|word| !word.starts_with('-'))
            .map(|word| word.to_lowercase())
            .skip_while(|word| !SUBCOMMANDS.contains(&word.as_str()));
        let subcommand = positional.next()?;
        let action = positional.next();
        match (subcommand.as_str(), action.as_deref()) {
            ("guard", _) => {
                let end = words.iter().position(|word| *word == "--")?;
                Self::of(&words[end + 1..].join(" "))
            }
            ("kill", _) => Some(Self::Kill),
            ("remove", _) => Some(Self::Remove),
            ("daemon", Some("stop")) => Some(Self::DaemonStop),
            _ => None,
        }
    }

    /// Why the user is asked, in the permission prompt.
    fn reason(self) -> String {
        let what = match self {
            Self::Kill => "`allot kill` ends a job, which may be another Claude session's",
            Self::Remove => {
                "`allot remove` takes a request out of the queue, which may be another Claude \
                 session's"
            }
            Self::DaemonStop => {
                "`allot daemon stop` stops allotd for every Claude session until you start it \
                 again"
            }
        };
        format!("{MCP_SERVER}: {what}. Allow it only if you asked for it.")
    }
}

/// Whether `word` names the `allot` CLI, by path or bare, with or without `.exe`.
fn is_allot(word: &str) -> bool {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let lowered = name.to_lowercase();
    lowered.strip_suffix(".exe").unwrap_or(&lowered) == "allot"
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HookOutput<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    hook_specific_output: Option<SpecificOutput<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_message: Option<&'a str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpecificOutput<'a> {
    hook_event_name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission_decision: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission_decision_reason: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    additional_context: Option<&'a str>,
}

/// The daemon calls the hooks make, behind a trait so tests can use a fake.
trait HookDaemon {
    /// See [`BlockingClient::leases`], for one session.
    fn leases(&self, session: &SessionKey) -> allot_client::Result<Vec<Lease>>;
    /// See [`BlockingClient::bind`].
    fn bind(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &BindRequest,
    ) -> allot_client::Result<()>;
    /// See [`BlockingClient::end_call`].
    fn end_call(&self, request: &CallEndedRequest) -> allot_client::Result<()>;
    /// See [`BlockingClient::session_notices`].
    fn notices(&self, session: &SessionKey) -> allot_client::Result<Vec<SessionNotice>>;
    /// See [`BlockingClient::mark_session_notice_delivered`].
    fn mark_delivered(&self, id: NoticeId, session: &SessionKey) -> allot_client::Result<bool>;
}

impl HookDaemon for BlockingClient {
    fn leases(&self, session: &SessionKey) -> allot_client::Result<Vec<Lease>> {
        BlockingClient::leases(
            self,
            &LeaseQuery {
                session: Some(session.clone()),
                state: None,
            },
        )
    }

    fn bind(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &BindRequest,
    ) -> allot_client::Result<()> {
        BlockingClient::bind(self, id, session, request)
    }

    fn end_call(&self, request: &CallEndedRequest) -> allot_client::Result<()> {
        BlockingClient::end_call(self, request)
    }

    fn notices(&self, session: &SessionKey) -> allot_client::Result<Vec<SessionNotice>> {
        BlockingClient::session_notices(self, session)
    }

    fn mark_delivered(&self, id: NoticeId, session: &SessionKey) -> allot_client::Result<bool> {
        BlockingClient::mark_session_notice_delivered(self, id, session)
    }
}

/// Whether the command line is `allot hook ...`, so argument errors must not exit 2.
pub fn invoked() -> bool {
    std::env::args_os().nth(1).as_deref() == Some(OsStr::new("hook"))
}

/// Reports an argument error of `allot hook` as a warning and lets the tool call through.
pub fn argument_error(error: &clap::Error) -> ExitCode {
    let first_line = error.to_string();
    let first_line = first_line.lines().next().unwrap_or_default();
    emit(&Outcome::Warn(format!(
        "{MCP_SERVER}: lease check skipped, the hook command is wrong ({first_line})"
    )))
}

/// Runs the PreToolUse check on the payload from stdin.
pub fn pre_tool() -> ExitCode {
    let stdin = match read_stdin() {
        Ok(stdin) => stdin,
        Err(error) => {
            return emit(&skipped(format_args!(
                "cannot read the hook input: {error}"
            )));
        }
    };
    let outcome = match setup() {
        Ok((paths, config)) => evaluate(&stdin, &config, |budget| {
            connect_within(&paths, &config, budget)
        }),
        Err(error) => skipped(format_args!("cannot load the configuration: {error}")),
    };
    emit(&outcome)
}

fn read_stdin() -> io::Result<String> {
    let mut stdin = String::new();
    io::stdin().read_to_string(&mut stdin)?;
    Ok(stdin)
}

fn setup() -> allot_shared::Result<(Paths, Config)> {
    let paths = Paths::from_env()?;
    let config = Config::load(&paths.config_file())?;
    Ok((paths, config))
}

/// A client with the hooks' short timeouts; it never starts allotd.
fn connect(paths: &Paths, config: &Config) -> allot_client::Result<BlockingClient> {
    connect_within(paths, config, Budget::Heavy)
}

/// A client with the timeouts of `budget`; it never starts allotd.
fn connect_within(
    paths: &Paths,
    config: &Config,
    budget: Budget,
) -> allot_client::Result<BlockingClient> {
    let (connect_timeout, request_timeout) = match budget {
        Budget::Heavy => (CONNECT_TIMEOUT, REQUEST_TIMEOUT),
        Budget::Light => (LIGHT_CONNECT_TIMEOUT, LIGHT_REQUEST_TIMEOUT),
    };
    BlockingClient::new(ClientOptions {
        connect_timeout,
        request_timeout,
        ..ClientOptions::local(paths, config, false)
    })
}

/// The shell a tool runs commands in, for the two tools the hooks handle.
fn shell(tool_name: &str) -> Option<Shell> {
    match tool_name {
        "Bash" => Some(Shell::Bash),
        "PowerShell" => Some(Shell::PowerShell),
        _ => None,
    }
}

/// Decides on one payload. `connect` is called with the budget of the command, and never for
/// other tools or for commands the user is asked about.
fn evaluate<D: HookDaemon>(
    stdin: &str,
    config: &Config,
    connect: impl FnOnce(Budget) -> allot_client::Result<D>,
) -> Outcome {
    let input: HookInput = match serde_json::from_str(stdin) {
        Ok(input) => input,
        Err(error) => return skipped(format_args!("unexpected hook input: {error}")),
    };
    let Some(shell) = shell(&input.tool_name) else {
        return Outcome::Pass;
    };
    let Some(line) = input.tool_input.command else {
        return Outcome::Pass;
    };
    let classifier = Classifier::new(&config.classifier);
    let commands = classifier.explain(&line, shell);
    // Before the lease check: the user decides these, whatever the session holds.
    if let Some(control) = commands
        .iter()
        .find_map(|simple| UserControl::of(&simple.command))
    {
        return Outcome::Ask(control.reason());
    }
    // `allot guard` runs its command only under its lease, so what it runs needs no check.
    let guard = commands.iter().find_map(|simple| simple.guard);
    let unguarded: Vec<SimpleCommand> = commands
        .into_iter()
        .filter(|simple| simple.guard.is_none())
        .collect();
    let (class, rule, command) = match classifier.classify_commands(&unguarded) {
        Classification::Heavy {
            class,
            matched_rule,
            command,
        } => (class, describe_rule(&matched_rule), command),
        _ => {
            let session = SessionKey(input.session_id);
            let call = reported_call(input.tool_use_id);
            bind_light(&session, call, line, guard, || connect(Budget::Light));
            return Outcome::Pass;
        }
    };
    let session = SessionKey(input.session_id);
    let found = connect(Budget::Heavy).and_then(|daemon| {
        let leases = daemon.leases(&session)?;
        Ok((daemon, leases))
    });
    let (daemon, leases) = match found {
        Ok(found) => found,
        // A stop by the user is a choice, so it lets commands through whatever fail_open says,
        // and only Claude is told, so it does not try to lease or restart allotd.
        Err(ClientError::Stopped(_)) => {
            return Outcome::Context {
                event: "PreToolUse",
                context: format!(
                    "{MCP_SERVER}: the user stopped allotd, so `{command}` runs without a lease. \
                     Run heavy commands without leases, and do not start allotd, until the user \
                     starts it again."
                ),
            };
        }
        Err(error) if config.hook.fail_open => {
            return skipped(format_args!(
                "allotd is unavailable, `{command}` runs unchecked: {error}"
            ));
        }
        Err(error) => {
            return Outcome::Deny(format!(
                "Blocked by {MCP_SERVER}: `{command}` is {} work, allotd is unavailable ({error}), \
                 and hook.fail_open is off. Ask the user to start it with `allot daemon start`, \
                 then retry.",
                class.as_str()
            ));
        }
    };
    let decision = judge(class, &rule, &command, &leases);
    if let (Ok(&id), Some(tool_use_id)) = (decision.as_ref(), reported_call(input.tool_use_id)) {
        let request = BindRequest {
            tool_use_id,
            command: Some(command),
        };
        // A failed bind only means a kill finds no processes; the command still runs.
        let _ = daemon.bind(id, &session, &request);
    }
    let window = Duration::from_secs(config.resize.window_secs);
    let told = notice::deliver(&daemon, &session, None, false, window);
    match (decision, told) {
        (Ok(_), None) => Outcome::Pass,
        (Ok(_), Some(context)) => Outcome::Context {
            event: "PreToolUse",
            context,
        },
        (Err(reason), None) => Outcome::Deny(reason),
        (Err(reason), Some(context)) => Outcome::Deny(format!("{context}\n\n{reason}")),
    }
}

/// Binds the light call `tool_use_id` running `line` to the lease of the `allot guard` it runs
/// through, or else to the newest granted active lease of `session`, if it holds one, so the
/// lease keeps the command while it runs. The call goes on whatever happens: allotd down, slow
/// or refusing only leaves it unbound.
fn bind_light<D: HookDaemon>(
    session: &SessionKey,
    tool_use_id: Option<String>,
    line: String,
    guard: Option<LeaseId>,
    connect: impl FnOnce() -> allot_client::Result<D>,
) {
    let Some(tool_use_id) = tool_use_id else {
        return;
    };
    let Ok(daemon) = connect() else {
        return;
    };
    let id = match guard {
        Some(id) => id,
        None => {
            let Ok(leases) = daemon.leases(session) else {
                return;
            };
            let Some(lease) = newest_active(leases.iter()) else {
                return;
            };
            lease.id
        }
    };
    let request = BindRequest {
        tool_use_id,
        command: Some(line),
    };
    // A failed bind only means the lease does not wait for this command; a guard refuses a
    // lease that is not this session's or not active by itself.
    let _ = daemon.bind(id, session, &request);
}

/// The tool call ID of a payload, unless it is missing or blank.
fn reported_call(tool_use_id: Option<String>) -> Option<String> {
    tool_use_id.filter(|id| !id.trim().is_empty())
}

/// The newest granted of the active `leases`.
fn newest_active<'a>(leases: impl Iterator<Item = &'a Lease>) -> Option<&'a Lease> {
    leases
        .filter(|lease| lease.state == LeaseState::Active)
        .max_by_key(|lease| (lease.granted_at_ms, lease.id.0))
}

/// The decision for a heavy `command` of `class`, given every lease of its session: the
/// covering active lease to bind the call to (the newest granted one), or the deny reason.
fn judge(class: JobClass, rule: &str, command: &str, leases: &[Lease]) -> Result<LeaseId, String> {
    let in_state = |state| leases.iter().filter(move |lease| lease.state == state);
    if let Some(lease) = newest_active(leases.iter().filter(|lease| covers(lease, class))) {
        return Ok(lease.id);
    }
    let name = class.as_str();
    if let Some(queued) = in_state(LeaseState::Queued).find(|lease| covers(lease, class)) {
        return Err(format!(
            "Blocked by {MCP_SERVER}: `{command}` is {name} work and lease {} (\"{}\") that \
             covers it is still queued. Keep waiting on it (acquire_lease with only lease_id \
             {}) until it is active, then retry. Do not acquire another lease for it.",
            queued.id.0, queued.label, queued.id.0
        ));
    }
    let mut reason = format!(
        "Blocked by {MCP_SERVER}: `{command}` is {name} work (rule `{rule}`) and this session \
         holds no active lease that covers it. Call acquire_lease from the {MCP_SERVER} MCP \
         server with a profile sized to this run (class \"{name}\" at most; a preset or custom \
         profile when it needs less) and the command as label, run the command once the lease \
         is active, then call release_lease."
    );
    for lease in in_state(LeaseState::Active) {
        // Writing to a String cannot fail.
        let _ = write!(
            reason,
            " Active lease {} (\"{}\") does not cover {name} work.",
            lease.id.0, lease.label
        );
    }
    Err(reason)
}

/// Whether `lease` reserves what a command of `class` uses: cores for CPU work, GPU time or
/// VRAM for GPU work. A benchmark lease has the machine to itself and covers everything.
fn covers(lease: &Lease, class: JobClass) -> bool {
    if lease.kind == LeaseKind::BenchmarkExclusive {
        return true;
    }
    let (cpu, gpu) = match class {
        JobClass::Light => (false, false),
        JobClass::CpuHeavy => (true, false),
        JobClass::GpuHeavy => (false, true),
        _ => (true, true),
    };
    let profile = &lease.profile;
    (!cpu || profile.cores > 0.0) && (!gpu || profile.gpu_pct > 0.0 || profile.vram_mb > 0)
}

/// A warning that the check was skipped; the hook fails open on its own errors.
fn skipped(why: std::fmt::Arguments<'_>) -> Outcome {
    Outcome::Warn(format!("{MCP_SERVER}: lease check skipped, {why}"))
}

/// The hook's stdout for `outcome`; `None` for [`Outcome::Pass`].
fn render(outcome: &Outcome) -> Option<String> {
    let output = match outcome {
        Outcome::Pass => return None,
        Outcome::Context { event, context } => HookOutput {
            hook_specific_output: Some(SpecificOutput {
                hook_event_name: event,
                permission_decision: None,
                permission_decision_reason: None,
                additional_context: Some(context),
            }),
            system_message: None,
        },
        Outcome::Warn(message) => HookOutput {
            hook_specific_output: None,
            system_message: Some(message),
        },
        Outcome::Deny(reason) => HookOutput {
            hook_specific_output: Some(SpecificOutput {
                hook_event_name: "PreToolUse",
                permission_decision: Some("deny"),
                permission_decision_reason: Some(reason),
                additional_context: None,
            }),
            system_message: None,
        },
        Outcome::Ask(reason) => HookOutput {
            hook_specific_output: Some(SpecificOutput {
                hook_event_name: "PreToolUse",
                permission_decision: Some("ask"),
                permission_decision_reason: Some(reason),
                additional_context: None,
            }),
            system_message: None,
        },
    };
    // Plain structs of strings always serialize.
    serde_json::to_string(&output).ok()
}

fn emit(outcome: &Outcome) -> ExitCode {
    if let Some(json) = render(outcome) {
        println!("{json}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{EndCause, JobProfile};
    use serde_json::Value;

    use super::{test_support::*, *};

    const BASH_CARGO_BUILD: &str = include_str!("../fixtures/hook/bash_cargo_build.json");
    const BASH_LIGHT: &str = include_str!("../fixtures/hook/bash_light.json");
    const BASH_HELP: &str = include_str!("../fixtures/hook/bash_cargo_build_help.json");
    const BASH_TRAIN: &str = include_str!("../fixtures/hook/bash_python_train.json");
    const POWERSHELL_CARGO_TEST: &str = include_str!("../fixtures/hook/powershell_cargo_test.json");
    const READ_TOOL: &str = include_str!("../fixtures/hook/read_tool.json");
    const FIXTURE_TOOL_USE: &str = "toolu_00000000000000000000test";

    /// The hook with any budget; the budget tests call `super::evaluate`.
    fn evaluate<D: HookDaemon>(
        stdin: &str,
        config: &Config,
        connect: impl FnOnce() -> allot_client::Result<D>,
    ) -> Outcome {
        super::evaluate(stdin, config, |_| connect())
    }

    fn with(leases: Vec<Lease>) -> impl FnOnce() -> allot_client::Result<FakeDaemon> {
        move || {
            Ok(FakeDaemon {
                leases,
                ..FakeDaemon::default()
            })
        }
    }

    fn denial(outcome: Outcome) -> String {
        match outcome {
            Outcome::Deny(reason) => reason,
            other => panic!("expected a deny, got {other:?}"),
        }
    }

    fn granted(id: i64, state: LeaseState, profile: JobProfile, at_ms: i64) -> Lease {
        Lease {
            granted_at_ms: Some(at_ms),
            ..lease(id, state, profile)
        }
    }

    #[test]
    fn test_evaluate_light_call_binds_the_newest_active_lease() {
        let daemon = FakeDaemon {
            leases: vec![
                granted(1, LeaseState::Active, cpu(), 1_000),
                granted(2, LeaseState::Active, gpu(), 2_000),
                granted(3, LeaseState::Released, cpu(), 3_000),
                lease(4, LeaseState::Queued, cpu()),
            ],
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_LIGHT, &Config::default(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert_eq!(daemon.asked(), [FIXTURE_SESSION]);
        let binds = daemon.binds();
        assert_eq!(binds.len(), 1);
        let (id, request) = &binds[0];
        assert_eq!(*id, LeaseId(2));
        assert_eq!(request.tool_use_id, FIXTURE_TOOL_USE);
        assert_eq!(
            request.command.as_deref(),
            Some("cd \"E:/project\" && ls -la target/debug && cat Cargo.toml")
        );
    }

    #[test]
    fn test_evaluate_light_call_beside_a_running_binding_adds_its_own() {
        // The lease already runs a script; allotd keeps both, so the call reports only itself.
        let mut running = granted(1, LeaseState::Active, cpu(), 1_000);
        running.bindings = vec![allot_shared::types::LeaseBinding {
            tool_use_id: "toolu_script".into(),
            bound_at_ms: 1_500,
            root: Some(allot_shared::types::BoundProcess {
                pid: 31_020,
                start_time: 2,
            }),
            guard: false,
            ended: false,
        }];
        let daemon = FakeDaemon {
            leases: vec![running],
            ..FakeDaemon::default()
        };
        evaluate(BASH_HELP, &Config::default(), || Ok(&daemon));
        let binds = daemon.binds();
        assert_eq!(binds.len(), 1);
        assert_eq!(binds[0].1.tool_use_id, FIXTURE_TOOL_USE);
    }

    #[test]
    fn test_evaluate_light_call_without_an_active_lease_binds_nothing() {
        let daemon = FakeDaemon {
            leases: vec![
                lease(1, LeaseState::Queued, cpu()),
                lease(2, LeaseState::Expired, cpu()),
            ],
            notices: vec![notice(42, EndCause::Killed, None)],
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_LIGHT, &Config::default(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert!(daemon.binds().is_empty());
        // Notices wait for PostToolUse, which reaches Claude at the same moment.
        assert!(daemon.delivered().is_empty());
    }

    #[test]
    fn test_evaluate_light_call_passes_silently_whatever_allotd_does() {
        let mut config = Config::default();
        config.hook.fail_open = false;
        assert_eq!(evaluate(BASH_LIGHT, &config, unreachable), Outcome::Pass);
        let stopped = || -> allot_client::Result<FakeDaemon> {
            Err(ClientError::Stopped(allot_shared::stop::StopRecord::now(
                allot_shared::stop::StoppedBy::Cli,
            )))
        };
        assert_eq!(evaluate(BASH_LIGHT, &config, stopped), Outcome::Pass);
        let down = FakeDaemon {
            down: true,
            ..FakeDaemon::default()
        };
        assert_eq!(evaluate(BASH_LIGHT, &config, || Ok(&down)), Outcome::Pass);
        let refusing = FakeDaemon {
            leases: vec![granted(1, LeaseState::Active, cpu(), 1_000)],
            fail_bind: true,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_LIGHT, &config, || Ok(&refusing));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_light_call_without_tool_use_id_never_connects() {
        let mut payload: Value = serde_json::from_str(BASH_LIGHT).unwrap();
        for tool_use_id in [Value::Null, Value::from(" ")] {
            payload["tool_use_id"] = tool_use_id;
            let outcome = evaluate(&payload.to_string(), &Config::default(), never);
            assert_eq!(outcome, Outcome::Pass);
        }
    }

    #[test]
    fn test_evaluate_asks_allotd_within_the_budget_of_the_command() {
        for (payload, expected) in [
            (BASH_LIGHT, Budget::Light),
            (BASH_HELP, Budget::Light),
            (BASH_CARGO_BUILD, Budget::Heavy),
        ] {
            let mut asked = None;
            super::evaluate(payload, &Config::default(), |budget| {
                asked = Some(budget);
                unreachable()
            });
            assert_eq!(asked, Some(expected), "{payload}");
        }
    }

    #[test]
    fn test_evaluate_other_tool_passes_without_daemon() {
        assert_eq!(
            evaluate(READ_TOOL, &Config::default(), never),
            Outcome::Pass
        );
    }

    #[test]
    fn test_evaluate_heavy_asks_daemon_for_the_payload_session() {
        let daemon = FakeDaemon::default();
        evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert_eq!(daemon.asked(), [FIXTURE_SESSION]);
    }

    #[test]
    fn test_evaluate_heavy_without_lease_denies_with_acquire_guidance() {
        let reason = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(vec![])));
        assert!(reason.contains("`cargo build --release`"), "{reason}");
        assert!(reason.contains("class \"cpu_heavy\""), "{reason}");
        assert!(
            reason.contains("cargo build|test|run|bench -> cpu_heavy"),
            "{reason}"
        );
        assert!(reason.contains("acquire_lease") && reason.contains("release_lease"));
    }

    #[test]
    fn test_evaluate_heavy_with_covering_active_lease_passes() {
        let leases = vec![lease(1, LeaseState::Active, cpu())];
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), with(leases));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_powershell_heavy_with_covering_lease_passes() {
        let leases = vec![lease(1, LeaseState::Active, cpu())];
        let outcome = evaluate(POWERSHELL_CARGO_TEST, &Config::default(), with(leases));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_powershell_heavy_without_lease_denies() {
        let outcome = evaluate(POWERSHELL_CARGO_TEST, &Config::default(), with(vec![]));
        assert!(denial(outcome).contains("`cargo test --workspace`"));
    }

    /// The Bash payload with `command` in place of its own.
    fn bash(command: &str) -> String {
        let mut payload: Value = serde_json::from_str(BASH_LIGHT).unwrap();
        payload["tool_input"]["command"] = command.into();
        payload.to_string()
    }

    #[test]
    fn test_evaluate_heredoc_body_that_is_only_text_passes() {
        for command in [
            "cat > note.md <<'EOF'\ncargo test\nEOF",
            "cat > note.md <<\"EOF\"\ncargo test\nEOF",
            "cat > note.md <<EOF\ncargo test\nEOF",
            "cat > note.md <<-EOF\n\tcargo test\n\tEOF",
            "git commit -F - <<'EOF'\nFix the build\n\ncargo test; allot kill 3\nEOF",
            "git commit -m \"$(cat <<'EOF'\nFix the 5\" case\n\ncargo test\nEOF\n)\"",
        ] {
            let daemon = FakeDaemon::default();
            let outcome = evaluate(&bash(command), &Config::default(), || Ok(&daemon));
            assert_eq!(outcome, Outcome::Pass, "{command}");
        }
    }

    #[test]
    fn test_evaluate_powershell_here_string_that_is_only_text_passes() {
        let mut payload: Value = serde_json::from_str(POWERSHELL_CARGO_TEST).unwrap();
        payload["tool_input"]["command"] = "Set-Content a.md @'\nit's\ncargo test\n'@".into();
        let daemon = FakeDaemon::default();
        let outcome = evaluate(&payload.to_string(), &Config::default(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_heredoc_fed_to_a_shell_denies() {
        for command in [
            "bash <<EOF\ncargo test\nEOF",
            "sh -s <<'EOF'\ncargo test\nEOF",
            "cat <<'EOF' | bash\ncargo test\nEOF",
        ] {
            let outcome = evaluate(&bash(command), &Config::default(), with(vec![]));
            assert!(denial(outcome).contains("`cargo test`"), "{command}");
        }
    }

    #[test]
    fn test_evaluate_command_in_a_quoted_substitution_is_checked() {
        let heavy = bash("echo \"$(cargo test)\"");
        let outcome = evaluate(&heavy, &Config::default(), with(vec![]));
        assert!(denial(outcome).contains("`cargo test`"));
        let control = bash("echo \"$(allot kill 3)\"");
        let outcome = evaluate(&control, &Config::default(), never);
        assert!(matches!(outcome, Outcome::Ask(_)), "{outcome:?}");
    }

    #[test]
    fn test_evaluate_heavy_command_beside_a_heredoc_denies() {
        for command in [
            "cat > note.md <<'EOF' && cargo test\ntext\nEOF",
            "cat > note.md <<'EOF'\ntext\nEOF\ncargo test",
        ] {
            let outcome = evaluate(&bash(command), &Config::default(), with(vec![]));
            assert!(denial(outcome).contains("`cargo test`"), "{command}");
        }
    }

    #[test]
    fn test_evaluate_ended_leases_do_not_cover() {
        let leases = vec![
            lease(1, LeaseState::Released, cpu()),
            lease(2, LeaseState::Expired, cpu()),
        ];
        denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(leases)));
    }

    #[test]
    fn test_evaluate_gpu_command_with_cpu_lease_denies_and_names_it() {
        let leases = vec![lease(3, LeaseState::Active, cpu())];
        let reason = denial(evaluate(BASH_TRAIN, &Config::default(), with(leases)));
        assert!(reason.contains("class \"gpu_heavy\""), "{reason}");
        assert!(reason.contains("Active lease 3 (\"job 3\") does not cover gpu_heavy"));
    }

    #[test]
    fn test_evaluate_custom_profile_with_vram_covers_gpu_command() {
        let leases = vec![lease(4, LeaseState::Active, gpu())];
        let outcome = evaluate(BASH_TRAIN, &Config::default(), with(leases));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_gpu_only_lease_does_not_cover_cpu_command() {
        let leases = vec![lease(4, LeaseState::Active, gpu())];
        denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(leases)));
    }

    #[test]
    fn test_evaluate_benchmark_lease_covers_everything() {
        let mut benchmark = lease(5, LeaseState::Active, gpu());
        benchmark.kind = LeaseKind::BenchmarkExclusive;
        benchmark.profile.vram_mb = 0;
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), with(vec![benchmark]));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_queued_covering_lease_says_wait() {
        let leases = vec![lease(6, LeaseState::Queued, cpu())];
        let reason = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(leases)));
        assert!(reason.contains("lease 6 (\"job 6\")") && reason.contains("still queued"));
        assert!(
            reason.contains("acquire_lease with only lease_id 6"),
            "{reason}"
        );
        assert!(!reason.contains("Call acquire_lease"), "{reason}");
    }

    #[test]
    fn test_evaluate_pass_binds_the_covering_lease_to_the_tool_call() {
        let daemon = FakeDaemon {
            leases: vec![lease(1, LeaseState::Active, cpu())],
            ..FakeDaemon::default()
        };
        evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        let binds = daemon.binds();
        assert_eq!(binds.len(), 1);
        let (id, request) = &binds[0];
        assert_eq!(*id, LeaseId(1));
        assert_eq!(request.tool_use_id, FIXTURE_TOOL_USE);
        assert_eq!(request.command.as_deref(), Some("cargo build --release"));
    }

    #[test]
    fn test_evaluate_binds_the_newest_granted_of_several_covering_leases() {
        let mut older = lease(7, LeaseState::Active, cpu());
        older.granted_at_ms = Some(1_000);
        let mut newer = lease(3, LeaseState::Active, cpu());
        newer.granted_at_ms = Some(2_000);
        let daemon = FakeDaemon {
            leases: vec![older, newer, lease(9, LeaseState::Active, gpu())],
            ..FakeDaemon::default()
        };
        evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert_eq!(daemon.binds()[0].0, LeaseId(3));
    }

    #[test]
    fn test_evaluate_deny_binds_nothing() {
        let daemon = FakeDaemon {
            leases: vec![lease(6, LeaseState::Queued, cpu())],
            ..FakeDaemon::default()
        };
        denial(evaluate(BASH_CARGO_BUILD, &Config::default(), || {
            Ok(&daemon)
        }));
        assert!(daemon.binds().is_empty());
    }

    #[test]
    fn test_evaluate_without_tool_use_id_passes_without_binding() {
        let mut payload: Value = serde_json::from_str(BASH_CARGO_BUILD).unwrap();
        for tool_use_id in [Value::Null, Value::from(" ")] {
            payload["tool_use_id"] = tool_use_id;
            let daemon = FakeDaemon {
                leases: vec![lease(1, LeaseState::Active, cpu())],
                ..FakeDaemon::default()
            };
            let outcome = evaluate(&payload.to_string(), &Config::default(), || Ok(&daemon));
            assert_eq!(outcome, Outcome::Pass);
            assert!(daemon.binds().is_empty());
        }
    }

    #[test]
    fn test_evaluate_failed_bind_still_passes() {
        let daemon = FakeDaemon {
            leases: vec![lease(1, LeaseState::Active, cpu())],
            fail_bind: true,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_pass_delivers_a_pending_notice_once() {
        let daemon = FakeDaemon {
            leases: vec![lease(1, LeaseState::Active, cpu())],
            notices: vec![notice(42, EndCause::Killed, Some("toolu_old"))],
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        let Outcome::Context { event, context } = outcome else {
            panic!("expected context, got {outcome:?}");
        };
        assert_eq!(event, "PreToolUse");
        assert!(
            context.starts_with("The user stopped `cargo build` (lease 42)"),
            "{context}"
        );
        assert_eq!(daemon.delivered(), [NoticeId(42)]);

        let again = evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert_eq!(again, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_deny_carries_a_pending_notice_before_the_reason() {
        let daemon = FakeDaemon {
            notices: vec![notice(43, EndCause::Removed, None)],
            ..FakeDaemon::default()
        };
        let reason = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), || {
            Ok(&daemon)
        }));
        let (told, blocked) = reason.split_once("\n\n").unwrap();
        assert!(told.contains("removed the queued request"), "{told}");
        assert!(blocked.starts_with("Blocked by allot"), "{blocked}");
    }

    #[test]
    fn test_evaluate_daemon_down_fails_open_with_warning() {
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), unreachable);
        let Outcome::Warn(message) = outcome else {
            panic!("expected a warning, got {outcome:?}");
        };
        assert!(message.contains("allotd is unavailable") && message.contains("cargo build"));
    }

    #[test]
    fn test_evaluate_daemon_down_with_fail_open_off_denies() {
        let mut config = Config::default();
        config.hook.fail_open = false;
        let reason = denial(evaluate(BASH_CARGO_BUILD, &config, unreachable));
        assert!(reason.contains("allot daemon start"), "{reason}");
    }

    #[test]
    fn test_evaluate_stopped_by_the_user_passes_and_tells_claude_even_with_fail_open_off() {
        let mut config = Config::default();
        config.hook.fail_open = false;
        let stopped = || -> allot_client::Result<FakeDaemon> {
            Err(ClientError::Stopped(allot_shared::stop::StopRecord::now(
                allot_shared::stop::StoppedBy::Cli,
            )))
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &config, stopped);
        let Outcome::Context { event, context } = outcome else {
            panic!("expected context for Claude, got {outcome:?}");
        };
        assert_eq!(event, "PreToolUse");
        assert!(
            context.contains("the user stopped allotd") && context.contains("cargo build"),
            "{context}"
        );
    }

    #[test]
    fn test_evaluate_malformed_input_warns() {
        let outcome = evaluate("not json", &Config::default(), never);
        assert!(matches!(outcome, Outcome::Warn(message) if message.contains("hook input")));
    }

    #[test]
    fn test_render_deny_uses_permission_decision() {
        let json: Value =
            serde_json::from_str(&render(&Outcome::Deny("why".into())).unwrap()).unwrap();
        let decision = &json["hookSpecificOutput"];
        assert_eq!(decision["hookEventName"], "PreToolUse");
        assert_eq!(decision["permissionDecision"], "deny");
        assert_eq!(decision["permissionDecisionReason"], "why");
        assert!(decision.get("additionalContext").is_none());
        assert!(json.get("systemMessage").is_none());
    }

    #[test]
    fn test_render_context_is_additional_context_only() {
        let outcome = Outcome::Context {
            event: "PostToolUseFailure",
            context: "fact".into(),
        };
        let json: Value = serde_json::from_str(&render(&outcome).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "PostToolUseFailure",
                    "additionalContext": "fact",
                },
            })
        );
    }

    #[test]
    fn test_render_ask_asks_the_user_with_the_reason() {
        let json: Value =
            serde_json::from_str(&render(&Outcome::Ask("why".into())).unwrap()).unwrap();
        let decision = &json["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "ask");
        assert_eq!(decision["permissionDecisionReason"], "why");
    }

    /// A payload of `tool` running `command`, from the light fixture.
    fn calling(tool: &str, command: &str) -> String {
        let mut input: Value = serde_json::from_str(BASH_LIGHT).unwrap();
        input["tool_name"] = tool.into();
        input["tool_input"]["command"] = command.into();
        input.to_string()
    }

    #[test]
    fn test_evaluate_asks_the_user_before_allot_controls_jobs_or_allotd() {
        for (tool, command, named) in [
            ("Bash", "allot kill 12", "`allot kill`"),
            (
                "Bash",
                "cargo fmt && ~/.allot/bin/allot remove 3",
                "`allot remove`",
            ),
            (
                "Bash",
                "sudo allot --color never daemon stop",
                "`allot daemon stop`",
            ),
            ("PowerShell", "allot.exe daemon stop", "`allot daemon stop`"),
            (
                "Bash",
                "allot guard --lease 5 -- allot kill 3",
                "`allot kill`",
            ),
            (
                "Bash",
                "allot --color never guard --lease 5 -- allot remove 3",
                "`allot remove`",
            ),
        ] {
            let outcome = evaluate(&calling(tool, command), &Config::default(), never);
            let Outcome::Ask(reason) = outcome else {
                panic!("expected an ask for {command}, got {outcome:?}");
            };
            assert!(reason.contains(named), "{reason}");
        }
    }

    #[test]
    fn test_evaluate_guarded_heavy_call_passes_and_binds_the_guards_lease() {
        let daemon = FakeDaemon::default();
        for command in [
            "allot guard --lease 12 -- cargo build --release",
            "cd app && nice allot guard --lease=12 -- bash -c 'cargo test'",
        ] {
            let mut asked = None;
            let outcome =
                super::evaluate(&calling("Bash", command), &Config::default(), |budget| {
                    asked = Some(budget);
                    Ok(&daemon)
                });
            assert_eq!(outcome, Outcome::Pass, "{command}");
            assert_eq!(asked, Some(Budget::Light), "{command}");
        }
        // The guard's lease needs no lookup: the guard checks it itself.
        assert!(daemon.asked().is_empty());
        let binds: Vec<(LeaseId, String)> = daemon
            .binds()
            .into_iter()
            .map(|(id, request)| (id, request.tool_use_id))
            .collect();
        let call = FIXTURE_TOOL_USE.to_owned();
        assert_eq!(binds, [(LeaseId(12), call.clone()), (LeaseId(12), call)]);
    }

    #[test]
    fn test_evaluate_judges_what_a_call_runs_beside_a_guard() {
        let command = "allot guard --lease 12 -- make; cargo build";
        let outcome = evaluate(
            &calling("Bash", command),
            &Config::default(),
            with(Vec::new()),
        );
        assert!(denial(outcome).contains("`cargo build`"));
    }

    #[test]
    fn test_evaluate_lets_other_allot_commands_and_mentions_through() {
        for command in [
            "allot daemon status",
            "allot status --json",
            "allot leases",
            "echo allot kill 12",
            "allot daemon start",
        ] {
            let outcome = evaluate(&calling("Bash", command), &Config::default(), unreachable);
            assert_eq!(outcome, Outcome::Pass, "{command}");
        }
    }

    #[test]
    fn test_render_warn_is_system_message_only() {
        let json: Value =
            serde_json::from_str(&render(&Outcome::Warn("hm".into())).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({ "systemMessage": "hm" }));
    }

    #[test]
    fn test_render_pass_prints_nothing() {
        assert_eq!(render(&Outcome::Pass), None);
    }

    /// Whatever the payload, the hook decides without panicking and prints valid JSON or
    /// nothing; heavy commands only reach the daemon lookup.
    fn assert_decides_cleanly(payload: &str) {
        let outcome = evaluate(payload, &Config::default(), unreachable);
        if let Some(json) = render(&outcome) {
            serde_json::from_str::<Value>(&json).unwrap();
        }
    }

    #[test]
    fn test_evaluate_malformed_payloads_never_panic() {
        let fixtures = [
            BASH_CARGO_BUILD,
            BASH_LIGHT,
            BASH_HELP,
            BASH_TRAIN,
            POWERSHELL_CARGO_TEST,
            READ_TOOL,
        ];
        for (seed, fixture) in (1..).zip(fixtures) {
            for payload in allot_shared::mutate::mutations(fixture, seed, 500) {
                assert_decides_cleanly(&payload);
            }
        }
    }

    #[test]
    fn test_evaluate_wrongly_typed_fields_warn() {
        let fixture: Value = serde_json::from_str(BASH_CARGO_BUILD).unwrap();
        let wrong = [
            serde_json::json!(42),
            serde_json::json!(["cargo", "build"]),
            serde_json::json!({ "command": 1 }),
        ];
        for field in ["session_id", "tool_name", "tool_input", "tool_use_id"] {
            for value in wrong.iter().chain(
                // Only the optional field may be null.
                (field != "tool_use_id").then_some(&Value::Null),
            ) {
                let mut payload = fixture.clone();
                payload[field] = value.clone();
                let outcome = evaluate(&payload.to_string(), &Config::default(), never);
                assert!(
                    matches!(&outcome, Outcome::Warn(message) if message.contains("hook input")),
                    "{field} = {value}: {outcome:?}"
                );
            }
        }
        let mut payload = fixture;
        payload["tool_input"]["command"] = serde_json::json!(["cargo", "build"]);
        let outcome = evaluate(&payload.to_string(), &Config::default(), never);
        assert!(matches!(outcome, Outcome::Warn(_)), "{outcome:?}");
    }
}
