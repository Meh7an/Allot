//! `allot hook ...`: the Claude Code hooks for the Bash and PowerShell tools.
//!
//! `pre-tool` (PreToolUse) denies heavy commands the session holds no covering active lease
//! for, and binds the covering lease to the tool call it lets through so a kill can find the
//! command's processes. Every other command is bound to the session's newest active lease, if
//! it holds one, so the lease is kept while a script it did not recognise runs. What a call runs
//! through `allot guard --lease N` is never denied, since the guard checks lease N itself, and
//! the call is bound to lease N. With `hook.automatic_leases` on, a heavy command that no
//! explicit lease covers gets an automatic lease from allotd in the same step, tied to its tool
//! call and ended with it. The hook waits for room for `hook.wait_secs`, and never past its own
//! timeout (`--timeout`, as registered; 10 s without it). When there is still none, the command is
//! denied and the request keeps its place: Claude waits for it with `acquire_lease`, and the
//! command's rerun, of the same agent, claims the lease. Background commands and subagents' calls
//! get a lease like any other. `post-tool`
//! (PostToolUse and PostToolUseFailure) tells allotd the call ended, tells Claude once when the
//! user stopped one of its jobs or removed a queued request, or when the session ran heavy work
//! with no lease, and after a heavy command that its explicit lease is still held. `prompt`
//! (UserPromptSubmit) tells the same notices with the next turn, for a session that runs no Bash
//! or PowerShell call meanwhile. It also takes the end signals (PostToolBatch, PermissionDenied,
//! Interrupt, Stop and SubagentStop; see [`ended`]), which hooks.json registers under it, all but
//! Interrupt.
//!
//! Exit code 2 from a hook blocks the tool call, and clap uses 2 for argument errors, so the
//! hooks always exit 0 and deny only through their JSON output. Light commands are never
//! denied, and wait on allotd for at most [`LIGHT_CONNECT_TIMEOUT`] to connect and
//! [`LIGHT_REQUEST_TIMEOUT`] for each of their two requests.

mod automatic;
mod ended;
mod notice;
mod post_tool;
mod prompt;
mod session_start;
#[cfg(test)]
mod test_support;

use std::{
    cell::Cell,
    ffi::OsStr,
    fmt::Write as _,
    io::{self, Read},
    process::ExitCode,
    time::{Duration, Instant},
};

use allot_client::{BlockingClient, ClientError, ClientOptions};
use allot_core::classifier::{Classification, Classifier, Shell, SimpleCommand, describe_rule};
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, BindRequest, CallEndedRequest, CallNotStartedRequest,
        LeaseQuery, StopRequest,
    },
    config::Config,
    paths::Paths,
    types::{Holder, JobClass, Lease, LeaseId, LeaseKind, LeaseState, NoticeId, SessionKey},
    ui::SessionNotice,
};
use serde::{Deserialize, Serialize};

use crate::nesting;

pub use post_tool::post_tool;
pub use prompt::prompt;
pub use session_start::session_start;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
/// A light command looks up the session's leases, then binds one: at most 150 ms in all.
const LIGHT_CONNECT_TIMEOUT: Duration = Duration::from_millis(50);
const LIGHT_REQUEST_TIMEOUT: Duration = Duration::from_millis(75);
/// A heavy command that may get an automatic lease: allotd sizes it from the history first. The
/// request's own wait for room comes on top of this.
const AUTOMATIC_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
/// The timeout of a hook registered by an Allot from before the hook knew its own: what
/// `pre-tool` assumes without `--timeout`.
const DEFAULT_HOOK_TIMEOUT: Duration = Duration::from_secs(10);
/// The PID of the Claude Code process, which Claude Code sets for its hooks and tools.
const CLAUDE_PID_VAR: &str = "CLAUDE_PID";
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
    /// The session's working directory when the command runs.
    #[serde(default)]
    cwd: Option<String>,
    /// Set for a subagent's call. Subagents share their parent's session, so this alone tells
    /// whose turn a call, and the automatic lease taken for it, belongs to.
    #[serde(default)]
    agent_id: Option<String>,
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
    /// A heavy command that may be given an automatic lease, so it also waits for the grant.
    Automatic,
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
    /// Like [`Outcome::Context`] for PreToolUse, and the user is shown `message`.
    ContextAndWarn { context: String, message: String },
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
    /// See [`BlockingClient::acquire`].
    fn acquire(&self, request: &AcquireRequest) -> allot_client::Result<AcquireResponse>;
    /// See [`BlockingClient::release`], for the lease alone.
    fn release(&self, id: LeaseId, session: &SessionKey) -> allot_client::Result<()>;
    /// See [`BlockingClient::bind`].
    fn bind(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &BindRequest,
    ) -> allot_client::Result<()>;
    /// See [`BlockingClient::end_call`].
    fn end_call(&self, request: &CallEndedRequest) -> allot_client::Result<()>;
    /// See [`BlockingClient::call_not_started`].
    fn not_started(&self, request: &CallNotStartedRequest) -> allot_client::Result<()>;
    /// See [`BlockingClient::calls_stopped`].
    fn stopped(&self, request: &StopRequest) -> allot_client::Result<()>;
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

    fn acquire(&self, request: &AcquireRequest) -> allot_client::Result<AcquireResponse> {
        BlockingClient::acquire(self, request)
    }

    fn release(&self, id: LeaseId, session: &SessionKey) -> allot_client::Result<()> {
        BlockingClient::release(self, id, session).map(drop)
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

    fn not_started(&self, request: &CallNotStartedRequest) -> allot_client::Result<()> {
        BlockingClient::call_not_started(self, request)
    }

    fn stopped(&self, request: &StopRequest) -> allot_client::Result<()> {
        BlockingClient::calls_stopped(self, request)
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

/// The seconds `pre-tool` waits for room at most, for a hook registered with `timeout_secs` as
/// its `--timeout` (`None`: no argument) when `hook.wait_secs` is `configured`; what `allot
/// doctor` reports.
pub fn longest_wait_secs(configured: u64, timeout_secs: Option<u64>) -> u64 {
    automatic::wait_secs(
        configured,
        timeout_secs.map_or(DEFAULT_HOOK_TIMEOUT, Duration::from_secs),
    )
}

/// Runs the PreToolUse check on the payload from stdin. `timeout_secs` is the timeout the hook
/// was registered with, which it must stay within.
pub fn pre_tool(timeout_secs: Option<u64>) -> ExitCode {
    let started = Instant::now();
    let timeout = timeout_secs.map_or(DEFAULT_HOOK_TIMEOUT, Duration::from_secs);
    let stdin = match read_stdin() {
        Ok(stdin) => stdin,
        Err(error) => {
            return emit(&skipped(format_args!(
                "cannot read the hook input: {error}"
            )));
        }
    };
    let heavy = Cell::new(false);
    let mut outcome = match setup() {
        Ok((paths, config)) => evaluate(
            &stdin,
            &config,
            |budget| {
                heavy.set(budget != Budget::Light);
                connect_within(&paths, &config, budget)
            },
            hook_holder,
            || timeout.saturating_sub(started.elapsed()),
        ),
        Err(error) => skipped(format_args!("cannot load the configuration: {error}")),
    };
    // Only for heavy commands: the count takes a process of its own.
    if heavy.get()
        && let Some(left) = nesting::low_headroom()
    {
        outcome = with_nesting(outcome, left);
    }
    emit(&outcome)
}

/// `outcome` with the warning that the session can nest only `left` more jobs, for a command
/// that runs. One that is blocked or skipped is warned about when it is tried again.
fn with_nesting(outcome: Outcome, left: u32) -> Outcome {
    let fact = nesting::describe(left);
    let told = match outcome {
        Outcome::Pass => None,
        Outcome::Context { context, .. } => Some(context),
        other => return other,
    };
    let context = format!("Allot measured that {fact}. Only a restart of the session clears it.");
    Outcome::ContextAndWarn {
        context: told.map_or(context.clone(), |told| format!("{told}\n{context}")),
        message: format!("{MCP_SERVER}: {fact}. Restart this session to clear it."),
    }
}

/// The holder of `session`'s leases, found from this hook's ancestors; `None` when Claude Code
/// is not among them or they cannot be read.
fn hook_holder(session: &SessionKey) -> Option<Holder> {
    let chain = allot_sampler::current_ancestry().ok()?;
    let claude_pid = std::env::var(CLAUDE_PID_VAR).ok();
    automatic::holder(&chain, session, claude_pid.as_deref())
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
        Budget::Automatic => (CONNECT_TIMEOUT, AUTOMATIC_REQUEST_TIMEOUT),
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
/// other tools or for commands the user is asked about. `holder` finds the holder of the
/// session's leases, and is only called to take an automatic lease. `time_left` says how long the
/// hook may still run before Claude Code cuts it off, and is only called to take one too.
fn evaluate<D: HookDaemon>(
    stdin: &str,
    config: &Config,
    connect: impl FnOnce(Budget) -> allot_client::Result<D>,
    holder: impl FnOnce(&SessionKey) -> Option<Holder>,
    time_left: impl Fn() -> Duration,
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
    let budget = if config.hook.automatic_leases {
        Budget::Automatic
    } else {
        Budget::Heavy
    };
    let found = connect(budget).and_then(|daemon| {
        let leases = daemon.leases(&session)?;
        Ok((daemon, leases))
    });
    let (daemon, mut leases) = match found {
        Ok(found) => found,
        Err(error) => return unavailable(config, &command, class, error),
    };
    let tool_use_id = reported_call(input.tool_use_id);
    let agent = reported_call(input.agent_id);
    let mut judgement = judge(class, &rule, &command, &leases, agent.as_deref());
    // A lease the hook took for a call it had to block is the session's own to claim: the rerun
    // takes it over. One that cannot be claimed is as good as absent.
    while let Judgement::Claim(id) = judgement {
        let claimed = tool_use_id.as_ref().is_none_or(|tool_use_id| {
            let request = BindRequest {
                tool_use_id: tool_use_id.clone(),
                command: Some(command.clone()),
            };
            daemon.bind(id, &session, &request).is_ok()
        });
        if claimed {
            break;
        }
        leases.retain(|lease| lease.id != id);
        judgement = judge(class, &rule, &command, &leases, agent.as_deref());
    }
    // Only a command that nothing covers gets an automatic lease; a covering queued lease of the
    // agent's own is waited for, as without the setting. A background command and a subagent's
    // get one like any other.
    if let Judgement::Uncovered(_) = judgement
        && config.hook.automatic_leases
        && let Some(tool_use_id) = tool_use_id.clone()
        && let Some(holder) = holder(&session)
    {
        let call = automatic::Call {
            holder,
            tool_use_id,
            agent_id: agent.clone(),
            cwd: input.cwd,
            class,
            command: command.clone(),
        };
        // While this hook waits, the rest of its reply waits too. A lease of the same agent that
        // is waiting for its rerun cannot move before the reply ends, so waiting for room that
        // it holds, or queues behind it, only wastes the wait.
        let wait_secs = if automatic::unclaimed(&leases, agent.as_deref()) {
            0
        } else {
            automatic::wait_secs(config.hook.wait_secs, time_left())
        };
        match automatic::take(&daemon, call, wait_secs) {
            Ok(automatic::Taken::Active) => judgement = Judgement::Automatic,
            Ok(automatic::Taken::Blocked(reason)) => judgement = Judgement::Queued(reason),
            Ok(automatic::Taken::Declined) => {}
            Err(error) => return unavailable(config, &command, class, error),
        }
    }
    if let (Judgement::Covered(id), Some(tool_use_id)) = (&judgement, tool_use_id) {
        let request = BindRequest {
            tool_use_id,
            command: Some(command),
        };
        // A failed bind only means a kill finds no processes; the command still runs.
        let _ = daemon.bind(*id, &session, &request);
    }
    let window = Duration::from_secs(config.resize.window_secs);
    let told = notice::deliver(&daemon, &session, None, false, window);
    match (judgement, told) {
        (Judgement::Covered(_) | Judgement::Claim(_) | Judgement::Automatic, None) => Outcome::Pass,
        (Judgement::Covered(_) | Judgement::Claim(_) | Judgement::Automatic, Some(context)) => {
            Outcome::Context {
                event: "PreToolUse",
                context,
            }
        }
        (Judgement::Queued(reason) | Judgement::Uncovered(reason), None) => Outcome::Deny(reason),
        (Judgement::Queued(reason) | Judgement::Uncovered(reason), Some(context)) => {
            Outcome::Deny(format!("{context}\n\n{reason}"))
        }
    }
}

/// What the hook does when allotd cannot answer about a heavy `command` of `class`.
fn unavailable(config: &Config, command: &str, class: JobClass, error: ClientError) -> Outcome {
    match error {
        // A stop by the user is a choice, so it lets commands through whatever fail_open says,
        // and only Claude is told, so it does not try to lease or restart allotd.
        ClientError::Stopped(_) => Outcome::Context {
            event: "PreToolUse",
            context: format!(
                "{MCP_SERVER}: the user stopped allotd, so `{command}` runs without a lease. \
                 Run heavy commands without leases, and do not start allotd, until the user \
                 starts it again."
            ),
        },
        error if config.hook.fail_open => skipped(format_args!(
            "allotd is unavailable, `{command}` runs unchecked: {error}"
        )),
        error => Outcome::Deny(format!(
            "Blocked by {MCP_SERVER}: `{command}` is {} work, allotd is unavailable ({error}), \
             and hook.fail_open is off. Ask the user to start it with `allot daemon start`, \
             then retry.",
            class.as_str()
        )),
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

/// The newest granted of the active `leases` the session asked for itself. An automatic lease
/// belongs to its own call, and allotd refuses to bind another call to it.
fn newest_active<'a>(leases: impl Iterator<Item = &'a Lease>) -> Option<&'a Lease> {
    leases
        .filter(|lease| lease.state == LeaseState::Active && lease.automatic.is_none())
        .max_by_key(|lease| (lease.granted_at_ms, lease.id.0))
}

/// How the leases of a session stand to one heavy command.
#[derive(Debug, PartialEq, Eq)]
enum Judgement {
    /// An active lease of the session's own covers it: the newest granted one.
    Covered(LeaseId),
    /// The command runs again after the hook blocked it for an automatic lease that has been
    /// granted since: the lease, which no call has claimed yet, is the command's to claim.
    Claim(LeaseId),
    /// The hook took an automatic lease for it, which allotd tied to the call.
    Automatic,
    /// A lease of the session's own that covers it is still queued; the reason says to wait.
    Queued(String),
    /// No lease covers it; the reason says to acquire one.
    Uncovered(String),
}

/// The judgement of a heavy `command` of `class` run by `agent` (`None` for the session's own
/// turn), given every lease of its session. An automatic lease belongs to its own call, so it
/// covers no other command and is not named in the reason; only one whose call the hook blocked
/// is claimed, or waited for while it is queued, by the next command of the same agent that it
/// reserves for. A lease of another agent, or of the session's own turn, is never taken over.
fn judge(
    class: JobClass,
    rule: &str,
    command: &str,
    leases: &[Lease],
    agent: Option<&str>,
) -> Judgement {
    let own = || leases.iter().filter(|lease| lease.automatic.is_none());
    let in_state = |state| own().filter(move |lease| lease.state == state);
    if let Some(lease) = newest_active(own().filter(|lease| covers(lease, class))) {
        return Judgement::Covered(lease.id);
    }
    let handed_over = || {
        leases
            .iter()
            .filter(|lease| reserves(lease, class))
            .filter(|lease| automatic::is_of_agent(lease, agent))
    };
    // Among the agent's blocked calls, the one whose command this is, then the newest.
    if let Some(lease) = handed_over()
        .filter(|lease| automatic::claimable(lease))
        .max_by_key(|lease| (lease.label == command, lease.granted_at_ms, lease.id.0))
    {
        return Judgement::Claim(lease.id);
    }
    let name = class.as_str();
    let queued = in_state(LeaseState::Queued)
        .find(|lease| covers(lease, class))
        .or_else(|| handed_over().find(|lease| lease.state == LeaseState::Queued));
    if let Some(queued) = queued {
        let ends = if queued.automatic.is_some() {
            format!(
                " {MCP_SERVER} ends it when the command ends, so do not release it after the \
                 command."
            )
        } else {
            String::new()
        };
        return Judgement::Queued(format!(
            "Blocked by {MCP_SERVER}: `{command}` is {name} work and lease {} (\"{}\") that \
             covers it is still queued. Keep waiting on it (acquire_lease with only lease_id \
             {}) until it is active, then retry. Do not acquire another lease for it.{ends}",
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
    Judgement::Uncovered(reason)
}

/// Whether `lease`, one the session asked for itself, reserves what a command of `class` uses:
/// cores for CPU work, GPU time or VRAM for GPU work. A benchmark lease has the machine to
/// itself and covers everything.
fn covers(lease: &Lease, class: JobClass) -> bool {
    // An automatic lease reserves for its own call, and allotd binds no other call to it.
    lease.automatic.is_none() && reserves(lease, class)
}

/// Whether `lease` reserves what a command of `class` uses, whichever call it is for.
fn reserves(lease: &Lease, class: JobClass) -> bool {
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
        Outcome::ContextAndWarn { context, message } => HookOutput {
            hook_specific_output: Some(SpecificOutput {
                hook_event_name: "PreToolUse",
                permission_decision: None,
                permission_decision_reason: None,
                additional_context: Some(context),
            }),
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
    use allot_shared::{
        api::ProfileSpec,
        types::{AutomaticCall, EndCause, JobProfile},
    };
    use serde_json::Value;

    use super::{test_support::*, *};

    const BASH_CARGO_BUILD: &str = include_str!("../fixtures/hook/bash_cargo_build.json");
    const BASH_LIGHT: &str = include_str!("../fixtures/hook/bash_light.json");
    const BASH_HELP: &str = include_str!("../fixtures/hook/bash_cargo_build_help.json");
    const BASH_TRAIN: &str = include_str!("../fixtures/hook/bash_python_train.json");
    const POWERSHELL_CARGO_TEST: &str = include_str!("../fixtures/hook/powershell_cargo_test.json");
    const READ_TOOL: &str = include_str!("../fixtures/hook/read_tool.json");
    /// A hook with all of its registered timeout left.
    const FULL_TIMEOUT: Duration = Duration::from_secs(330);
    const FIXTURE_TOOL_USE: &str = "toolu_00000000000000000000test";

    /// The hook with any budget; the budget tests call `super::evaluate`.
    fn evaluate<D: HookDaemon>(
        stdin: &str,
        config: &Config,
        connect: impl FnOnce() -> allot_client::Result<D>,
    ) -> Outcome {
        super::evaluate(
            stdin,
            config,
            |_| connect(),
            |_| Some(fixture_holder()),
            || FULL_TIMEOUT,
        )
    }

    /// The Claude Code process of the fixture session.
    fn fixture_holder() -> Holder {
        Holder {
            session: SessionKey(FIXTURE_SESSION.into()),
            pid: 4_242,
            pid_start_time: 1,
        }
    }

    /// The default configuration with automatic leases on.
    fn automatic_on() -> Config {
        let mut config = Config::default();
        config.hook.automatic_leases = true;
        config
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
            super::evaluate(
                payload,
                &Config::default(),
                |budget| {
                    asked = Some(budget);
                    unreachable()
                },
                |_| None,
                || FULL_TIMEOUT,
            );
            assert_eq!(asked, Some(expected), "{payload}");
        }
    }

    #[test]
    fn test_evaluate_gives_a_heavy_command_the_budget_for_a_grant_only_with_the_setting_on() {
        let mut asked = None;
        super::evaluate(
            BASH_CARGO_BUILD,
            &automatic_on(),
            |budget| {
                asked = Some(budget);
                unreachable()
            },
            |_| None,
            || FULL_TIMEOUT,
        );
        assert_eq!(asked, Some(Budget::Automatic));
        // Light commands never wait for a grant, whatever the setting says.
        asked = None;
        super::evaluate(
            BASH_LIGHT,
            &automatic_on(),
            |budget| {
                asked = Some(budget);
                unreachable()
            },
            |_| None,
            || FULL_TIMEOUT,
        );
        assert_eq!(asked, Some(Budget::Light));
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

    /// `payload` after `change`.
    fn edited(payload: &str, change: impl FnOnce(&mut Value)) -> String {
        let mut value: Value = serde_json::from_str(payload).unwrap();
        change(&mut value);
        value.to_string()
    }

    /// An active automatic lease for another call, as a parallel command's: bound to it since
    /// its grant.
    fn automatic_lease(id: i64) -> Lease {
        Lease {
            automatic: Some(AutomaticCall::new("toolu_other")),
            bindings: vec![allot_shared::types::LeaseBinding::of_call(
                "toolu_other",
                1_000,
            )],
            ..granted(id, LeaseState::Active, cpu(), 1_000)
        }
    }

    /// An automatic lease for a call the hook blocked: granted since, and claimed by no call.
    fn handed_over(id: i64, state: LeaseState) -> Lease {
        Lease {
            automatic: Some(AutomaticCall::new("toolu_blocked")),
            ..granted(id, state, cpu(), 1_000)
        }
    }

    #[test]
    fn test_evaluate_automatic_off_asks_for_no_lease() {
        let daemon = FakeDaemon::default();
        let outcome = evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert!(denial(outcome).contains("Call acquire_lease"));
        assert!(daemon.acquires().is_empty() && daemon.releases().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_takes_a_lease_for_the_call_when_there_is_room() {
        let daemon = FakeDaemon::default();
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        let acquires = daemon.acquires();
        assert_eq!(acquires.len(), 1);
        let request = &acquires[0];
        assert_eq!(request.holder, fixture_holder());
        assert_eq!(request.profile, ProfileSpec::Class(JobClass::CpuHeavy));
        assert_eq!(request.kind, LeaseKind::Normal);
        assert_eq!(request.label, "cargo build --release");
        assert_eq!(request.cwd.as_deref(), Some("E:\\project"));
        assert_eq!((request.min_cores, request.min_ram_mb), (None, None));
        assert_eq!(request.wait_timeout_secs, 60);
        assert_eq!(
            request.automatic,
            Some(AutomaticCall::new(FIXTURE_TOOL_USE))
        );
        // allotd ties the lease to the call itself.
        assert!(daemon.binds().is_empty() && daemon.releases().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_works_in_powershell_too() {
        let daemon = FakeDaemon::default();
        let outcome = evaluate(POWERSHELL_CARGO_TEST, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert_eq!(daemon.acquires()[0].label, "cargo test --workspace");
    }

    #[test]
    fn test_evaluate_automatic_uses_a_covering_explicit_lease_first() {
        let daemon = FakeDaemon {
            leases: vec![lease(1, LeaseState::Active, cpu())],
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert!(daemon.acquires().is_empty());
        let binds = daemon.binds();
        assert_eq!(binds.len(), 1);
        assert_eq!(binds[0].0, LeaseId(1));
    }

    #[test]
    fn test_evaluate_automatic_lease_of_another_call_covers_nothing() {
        // Binding a second command to it would be refused, and ends its own early.
        let daemon = FakeDaemon {
            leases: vec![automatic_lease(5)],
            next_id: 6,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert_eq!(daemon.acquires().len(), 1);
        assert!(daemon.binds().is_empty());
        let granted = [automatic_lease(5)];
        assert!(!covers(&granted[0], JobClass::CpuHeavy));
        assert_eq!(newest_active(granted.iter()), None);
    }

    #[test]
    fn test_evaluate_automatic_lease_of_another_call_is_not_named_in_the_deny() {
        let leases = vec![automatic_lease(5), lease(2, LeaseState::Active, gpu())];
        let reason = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(leases)));
        assert!(reason.contains("Active lease 2"), "{reason}");
        assert!(!reason.contains("Active lease 5"), "{reason}");
    }

    #[test]
    fn test_evaluate_automatic_waits_for_a_covering_queued_lease_of_its_own() {
        let daemon = FakeDaemon {
            leases: vec![lease(6, LeaseState::Queued, cpu())],
            ..FakeDaemon::default()
        };
        let reason = denial(evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon)));
        assert!(reason.contains("still queued"), "{reason}");
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_no_room_hands_the_request_to_claude() {
        let daemon = FakeDaemon {
            acquire: Acquire::Queues,
            next_id: 9,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        let reason = denial(outcome);
        assert!(
            reason.contains("`cargo build --release` is cpu_heavy work"),
            "{reason}"
        );
        assert!(reason.contains("lease 9"), "{reason}");
        assert!(
            reason.contains("benchmark lease 7 holds the machine."),
            "{reason}"
        );
        assert!(reason.contains("Estimated wait: about 4 min."), "{reason}");
        assert!(reason.contains("acquire_lease"), "{reason}");
        assert!(reason.contains("only lease_id 9"), "{reason}");
        assert!(reason.contains("do not call release_lease"), "{reason}");
        assert_eq!(daemon.acquires().len(), 1);
        // The request keeps its place for the call that claims it.
        assert!(daemon.releases().is_empty() && daemon.binds().is_empty());
    }

    #[test]
    fn test_longest_wait_secs_is_five_seconds_less_than_the_timeout_it_plans_for() {
        // No `--timeout`: the hook plans for 10 s.
        assert_eq!(longest_wait_secs(60, None), 5);
        assert_eq!(longest_wait_secs(3, None), 3);
        assert_eq!(longest_wait_secs(0, None), 0);
        assert_eq!(longest_wait_secs(60, Some(330)), 60);
        assert_eq!(longest_wait_secs(60, Some(40)), 35);
        assert_eq!(longest_wait_secs(60, Some(5)), 0);
    }

    #[test]
    fn test_evaluate_automatic_waits_as_long_as_the_setting_says() {
        let daemon = FakeDaemon::default();
        let mut config = automatic_on();
        config.hook.wait_secs = 25;
        evaluate(BASH_CARGO_BUILD, &config, || Ok(&daemon));
        assert_eq!(daemon.acquires()[0].wait_timeout_secs, 25);
        // No wait at all still hands the request over when there is no room.
        config.hook.wait_secs = 0;
        let queued = FakeDaemon {
            acquire: Acquire::Queues,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &config, || Ok(&queued));
        assert!(denial(outcome).contains("only lease_id 1"));
        assert_eq!(queued.acquires()[0].wait_timeout_secs, 0);
    }

    #[test]
    fn test_evaluate_automatic_never_waits_past_the_timeout_it_was_registered_with() {
        // An older registration keeps its 10 s, and so does a hook that is not told its own.
        for (left, waits) in [(10, 5), (9, 4), (5, 0), (1, 0), (330, 60)] {
            let daemon = FakeDaemon::default();
            super::evaluate(
                BASH_CARGO_BUILD,
                &automatic_on(),
                |_| Ok(&daemon),
                |_| Some(fixture_holder()),
                || Duration::from_secs(left),
            );
            assert_eq!(
                daemon.acquires()[0].wait_timeout_secs,
                waits,
                "{left} s left"
            );
        }
    }

    #[test]
    fn test_evaluate_automatic_removed_while_waiting_tells_claude_to_stop() {
        let daemon = FakeDaemon {
            acquire: Acquire::Removed,
            next_id: 9,
            ..FakeDaemon::default()
        };
        let reason = denial(evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon)));
        assert!(reason.contains("the user removed the request"), "{reason}");
        assert!(reason.contains("tell the user"), "{reason}");
        assert!(!reason.contains("acquire_lease"), "{reason}");
        assert!(daemon.releases().is_empty() && daemon.binds().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_dropped_while_waiting_denies_as_before() {
        let before = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(vec![])));
        let daemon = FakeDaemon {
            acquire: Acquire::Expires,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(denial(outcome), before);
        // Nothing is left to release.
        assert!(daemon.releases().is_empty());
    }

    #[test]
    fn test_evaluate_claims_the_lease_handed_over_for_the_rerun() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Active)],
            ..FakeDaemon::default()
        };
        // Even a changed command of the lease's class takes it over, with the setting off too.
        for config in [automatic_on(), Config::default()] {
            let outcome = evaluate(BASH_CARGO_BUILD, &config, || Ok(&daemon));
            assert_eq!(outcome, Outcome::Pass);
        }
        let binds = daemon.binds();
        assert_eq!(binds.len(), 2);
        assert_eq!(binds[0].0, LeaseId(9));
        assert_eq!(binds[0].1.tool_use_id, FIXTURE_TOOL_USE);
        assert_eq!(binds[0].1.command.as_deref(), Some("cargo build --release"));
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_a_light_command_leaves_the_handed_over_lease_alone() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Active)],
            ..FakeDaemon::default()
        };
        assert_eq!(
            evaluate(BASH_LIGHT, &automatic_on(), || Ok(&daemon)),
            Outcome::Pass
        );
        assert!(daemon.binds().is_empty() && daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_another_class_does_not_claim_the_handed_over_lease() {
        let daemon = FakeDaemon {
            leases: vec![Lease {
                profile: gpu(),
                ..handed_over(9, LeaseState::Active)
            }],
            next_id: 10,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert!(daemon.binds().is_empty());
        assert_eq!(daemon.acquires().len(), 1);
    }

    #[test]
    fn test_evaluate_a_lease_that_cannot_be_claimed_gets_its_own_request() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Active)],
            fail_bind: true,
            next_id: 10,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(outcome, Outcome::Pass);
        assert_eq!(daemon.acquires().len(), 1);
        // With the setting off, the command is denied instead of running unleased.
        let off = evaluate(BASH_CARGO_BUILD, &Config::default(), || Ok(&daemon));
        assert!(denial(off).contains("Call acquire_lease"));
    }

    #[test]
    fn test_evaluate_a_queued_handed_over_lease_is_waited_for_not_asked_again() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Queued)],
            ..FakeDaemon::default()
        };
        let reason = denial(evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon)));
        assert!(reason.contains("lease 9"), "{reason}");
        assert!(reason.contains("still queued"), "{reason}");
        assert!(reason.contains("do not release it"), "{reason}");
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_an_explicit_covering_lease_goes_before_the_handed_over_one() {
        let daemon = FakeDaemon {
            leases: vec![
                handed_over(9, LeaseState::Active),
                lease(1, LeaseState::Active, cpu()),
            ],
            ..FakeDaemon::default()
        };
        evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(daemon.binds()[0].0, LeaseId(1));
    }

    #[test]
    fn test_evaluate_automatic_from_an_older_allotd_releases_the_lease_and_denies_as_before() {
        let before = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(vec![])));
        let daemon = FakeDaemon {
            acquire: Acquire::DropsTheMark,
            next_id: 4,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(denial(outcome), before);
        // It kept an explicit lease that nothing would end with the command.
        assert_eq!(daemon.releases(), [LeaseId(4)]);
        assert!(daemon.binds().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_refused_request_denies_as_before() {
        let before = denial(evaluate(BASH_CARGO_BUILD, &Config::default(), with(vec![])));
        for status in [409, 422] {
            let daemon = FakeDaemon {
                acquire: Acquire::Refuses(status),
                ..FakeDaemon::default()
            };
            let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
            assert_eq!(denial(outcome), before);
            assert!(daemon.releases().is_empty());
        }
    }

    #[test]
    fn test_evaluate_automatic_no_answer_is_allotd_unavailable() {
        let daemon = FakeDaemon {
            acquire: Acquire::TimesOut,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        let Outcome::Warn(message) = outcome else {
            panic!("expected a warning, got {outcome:?}");
        };
        assert!(message.contains("allotd is unavailable"), "{message}");
        let mut closed = automatic_on();
        closed.hook.fail_open = false;
        let reason = denial(evaluate(BASH_CARGO_BUILD, &closed, || Ok(&daemon)));
        assert!(reason.contains("allot daemon start"), "{reason}");
    }

    #[test]
    fn test_evaluate_automatic_allotd_down_or_stopped_is_as_before() {
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), unreachable);
        assert!(matches!(outcome, Outcome::Warn(_)), "{outcome:?}");
        let mut closed = automatic_on();
        closed.hook.fail_open = false;
        let reason = denial(evaluate(BASH_CARGO_BUILD, &closed, unreachable));
        assert!(reason.contains("allot daemon start"), "{reason}");
        let stopped = || -> allot_client::Result<FakeDaemon> {
            Err(ClientError::Stopped(allot_shared::stop::StopRecord::now(
                allot_shared::stop::StoppedBy::Cli,
            )))
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &closed, stopped);
        assert!(matches!(outcome, Outcome::Context { .. }), "{outcome:?}");
        let down = FakeDaemon {
            down: true,
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&down));
        assert!(matches!(outcome, Outcome::Warn(_)), "{outcome:?}");
    }

    #[test]
    fn test_evaluate_automatic_a_call_without_an_id_is_denied_as_before() {
        let no_call = edited(BASH_CARGO_BUILD, |payload| {
            payload["tool_use_id"] = " ".into();
        });
        let daemon = FakeDaemon::default();
        let outcome = evaluate(&no_call, &automatic_on(), || Ok(&daemon));
        assert!(denial(outcome).contains("Call acquire_lease"));
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_background_and_subagent_calls_get_a_lease_like_any_other() {
        let background = edited(BASH_CARGO_BUILD, |payload| {
            payload["tool_input"]["run_in_background"] = true.into();
        });
        let subagent = edited(BASH_CARGO_BUILD, |payload| {
            payload["agent_id"] = "agent_1".into();
        });
        let foreground = edited(BASH_CARGO_BUILD, |payload| {
            payload["tool_input"]["run_in_background"] = false.into();
        });
        for (payload, agent) in [
            (background, None),
            (subagent, Some("agent_1")),
            (foreground, None),
        ] {
            let daemon = FakeDaemon::default();
            assert_eq!(
                evaluate(&payload, &automatic_on(), || Ok(&daemon)),
                Outcome::Pass,
                "{payload}"
            );
            let asked = daemon.acquires();
            assert_eq!(asked.len(), 1, "{payload}");
            let call = asked[0].automatic.as_ref().unwrap();
            assert_eq!(call.tool_use_id, FIXTURE_TOOL_USE);
            assert_eq!(call.agent_id.as_deref(), agent, "{payload}");
        }
    }

    /// A call of `agent` in the fixture session.
    fn of_agent(agent: &str) -> String {
        edited(BASH_CARGO_BUILD, |payload| {
            payload["agent_id"] = agent.into();
        })
    }

    /// `lease` as taken for a call of `agent`.
    fn for_agent(lease: Lease, agent: Option<&str>) -> Lease {
        let mut call = lease.automatic.clone().unwrap();
        call.agent_id = agent.map(str::to_owned);
        Lease {
            automatic: Some(call),
            ..lease
        }
    }

    #[test]
    fn test_evaluate_a_rerun_claims_only_a_lease_of_its_own_agent() {
        let daemon = FakeDaemon {
            leases: vec![
                // The session's own blocked call, and another subagent's.
                handed_over(9, LeaseState::Active),
                for_agent(handed_over(8, LeaseState::Active), Some("agent_2")),
                for_agent(handed_over(7, LeaseState::Active), Some("agent_1")),
            ],
            ..FakeDaemon::default()
        };
        assert_eq!(
            evaluate(&of_agent("agent_1"), &automatic_on(), || Ok(&daemon)),
            Outcome::Pass
        );
        assert_eq!(daemon.binds()[0].0, LeaseId(7));
        // The session's own turn takes its own, and never a subagent's.
        evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(daemon.binds()[1].0, LeaseId(9));
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_a_lease_of_another_agent_is_not_claimed_and_gets_its_own_request() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Active)],
            next_id: 10,
            ..FakeDaemon::default()
        };
        assert_eq!(
            evaluate(&of_agent("agent_1"), &automatic_on(), || Ok(&daemon)),
            Outcome::Pass
        );
        assert!(daemon.binds().is_empty());
        let asked = daemon.acquires();
        assert_eq!(asked.len(), 1);
        // The session's own lease waits for its own rerun, which does not stop a subagent's wait.
        assert_eq!(asked[0].wait_timeout_secs, 60);
    }

    #[test]
    fn test_evaluate_a_queued_lease_of_another_agent_is_not_waited_for() {
        let daemon = FakeDaemon {
            leases: vec![handed_over(9, LeaseState::Queued)],
            ..FakeDaemon::default()
        };
        assert_eq!(
            evaluate(&of_agent("agent_1"), &automatic_on(), || Ok(&daemon)),
            Outcome::Pass
        );
        assert_eq!(daemon.acquires().len(), 1);
        // The session's own turn still waits for it.
        let reason = denial(evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon)));
        assert!(reason.contains("lease 9"), "{reason}");
        assert_eq!(daemon.acquires().len(), 1);
    }

    #[test]
    fn test_evaluate_a_rerun_prefers_the_lease_for_its_own_command() {
        let other = Lease {
            label: "cargo test --workspace".into(),
            ..granted(9, LeaseState::Active, cpu(), 5_000)
        };
        let other = Lease {
            automatic: Some(AutomaticCall::new("toolu_other_block")),
            ..other
        };
        let same = Lease {
            label: "cargo build --release".into(),
            ..handed_over(8, LeaseState::Active)
        };
        let daemon = FakeDaemon {
            leases: vec![other, same],
            ..FakeDaemon::default()
        };
        evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(daemon.binds()[0].0, LeaseId(8));
    }

    #[test]
    fn test_evaluate_a_call_does_not_wait_while_its_agent_has_a_lease_that_waits_for_a_rerun() {
        // Queued or granted, of another class than the command, so that nothing claims it here.
        for state in [LeaseState::Queued, LeaseState::Active] {
            let daemon = FakeDaemon {
                leases: vec![Lease {
                    profile: gpu(),
                    ..handed_over(9, state)
                }],
                acquire: Acquire::Queues,
                next_id: 10,
                ..FakeDaemon::default()
            };
            let reason = denial(evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon)));
            assert!(reason.contains("lease 10"), "{reason}");
            let asked = daemon.acquires();
            assert_eq!(asked.len(), 1, "{state:?}");
            assert_eq!(asked[0].wait_timeout_secs, 0, "{state:?}");
        }
        // A lease that is running does not stop the wait.
        let daemon = FakeDaemon {
            leases: vec![automatic_lease(9)],
            ..FakeDaemon::default()
        };
        evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert_eq!(daemon.acquires()[0].wait_timeout_secs, 60);
    }

    #[test]
    fn test_evaluate_automatic_without_a_holder_asks_for_no_lease() {
        let daemon = FakeDaemon::default();
        let outcome = super::evaluate(
            BASH_CARGO_BUILD,
            &automatic_on(),
            |_| Ok(&daemon),
            |_| None,
            || FULL_TIMEOUT,
        );
        assert!(denial(outcome).contains("Call acquire_lease"));
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_evaluate_automatic_only_looks_for_the_holder_when_it_asks_for_a_lease() {
        let covered = FakeDaemon {
            leases: vec![lease(1, LeaseState::Active, cpu())],
            ..FakeDaemon::default()
        };
        let outcome = super::evaluate(
            BASH_CARGO_BUILD,
            &automatic_on(),
            |_| Ok(&covered),
            |_| panic!("a covered command needs no holder"),
            || FULL_TIMEOUT,
        );
        assert_eq!(outcome, Outcome::Pass);
        let light = super::evaluate(
            BASH_LIGHT,
            &automatic_on(),
            |_| Ok(&covered),
            |_| panic!("a light command needs no holder"),
            || FULL_TIMEOUT,
        );
        assert_eq!(light, Outcome::Pass);
    }

    #[test]
    fn test_evaluate_automatic_grant_delivers_a_pending_notice() {
        let daemon = FakeDaemon {
            notices: vec![notice(42, EndCause::Killed, None)],
            ..FakeDaemon::default()
        };
        let outcome = evaluate(BASH_CARGO_BUILD, &automatic_on(), || Ok(&daemon));
        assert!(matches!(outcome, Outcome::Context { .. }), "{outcome:?}");
        assert_eq!(daemon.delivered(), [NoticeId(42)]);
    }

    #[test]
    fn test_evaluate_automatic_light_call_binds_only_leases_of_its_own() {
        // The automatic lease is the newest granted, and still not the one to bind.
        let mut newer = automatic_lease(2);
        newer.granted_at_ms = Some(9_000);
        let daemon = FakeDaemon {
            leases: vec![granted(1, LeaseState::Active, cpu(), 1_000), newer],
            ..FakeDaemon::default()
        };
        evaluate(BASH_LIGHT, &automatic_on(), || Ok(&daemon));
        let binds = daemon.binds();
        assert_eq!(binds.len(), 1);
        assert_eq!(binds[0].0, LeaseId(1));
        assert!(daemon.acquires().is_empty());
    }

    #[test]
    fn test_light_path_keeps_its_budget_with_automatic_leases_on() {
        // The light path is the lease lookup and the bind, each within the request timeout after
        // the connect one: what the setting adds applies to heavy commands only.
        assert_eq!(LIGHT_CONNECT_TIMEOUT, Duration::from_millis(50));
        assert_eq!(LIGHT_REQUEST_TIMEOUT, Duration::from_millis(75));
        let daemon = FakeDaemon {
            leases: vec![granted(1, LeaseState::Active, cpu(), 1_000)],
            ..FakeDaemon::default()
        };
        let mut connects = 0;
        super::evaluate(
            BASH_LIGHT,
            &automatic_on(),
            |budget| {
                connects += 1;
                assert_eq!(budget, Budget::Light);
                Ok(&daemon)
            },
            |_| panic!("a light command needs no holder"),
            || FULL_TIMEOUT,
        );
        assert_eq!(connects, 1);
        // One lookup and one bind, as with the setting off.
        assert_eq!(daemon.asked().len(), 1);
        assert_eq!(daemon.binds().len(), 1);
        assert!(daemon.acquires().is_empty() && daemon.releases().is_empty());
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
            let outcome = super::evaluate(
                &calling("Bash", command),
                &Config::default(),
                |budget| {
                    asked = Some(budget);
                    Ok(&daemon)
                },
                |_| None,
                || FULL_TIMEOUT,
            );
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
    fn test_with_nesting_tells_claude_and_the_user_beside_the_notices() {
        let told = Outcome::Context {
            event: "PreToolUse",
            context: "a notice".into(),
        };
        let json: Value = serde_json::from_str(&render(&with_nesting(told, 5)).unwrap()).unwrap();
        let context = json["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(context.starts_with("a notice\n"), "{context}");
        assert!(context.contains("with 5 left"), "{context}");
        assert!(
            json["hookSpecificOutput"]
                .get("permissionDecision")
                .is_none()
        );
        let message = json["systemMessage"].as_str().unwrap();
        assert!(message.contains("Restart this session"), "{message}");
        assert!(matches!(
            with_nesting(Outcome::Pass, 0),
            Outcome::ContextAndWarn { .. }
        ));
    }

    #[test]
    fn test_with_nesting_leaves_a_blocked_command_blocked() {
        let denied = Outcome::Deny("why".into());
        assert_eq!(with_nesting(denied, 0), Outcome::Deny("why".into()));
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
