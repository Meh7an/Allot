//! Runs the built `allot hook pre-tool` and `post-tool` against a real allotd in a throwaway
//! home, with `hook.automatic_leases` on and off: a heavy command gets a lease tied to its tool
//! call, the post hook ends it, and a command that does not fit waits for room, is blocked with
//! its request still queued, and is claimed by the command's rerun once Claude has taken the
//! lease over.
//!
//! The daemon is the `allotd` the workspace build leaves beside `allot` (`cargo test
//! --workspace` builds it), started and stopped through `allot daemon`, so these tests never
//! touch the installed one. The test process is the Claude Code process the hook finds, through
//! `CLAUDE_PID`.

use std::{
    env, fs,
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::PathBuf,
    process::{self, Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use allot_client::{BlockingClient, ClientOptions};
use allot_shared::{
    api::{AcquireRequest, LeaseQuery, ProfileSpec},
    config::Config,
    paths::Paths,
    platform::HOME_VAR,
    types::{EndCause, Holder, JobProfile, Lease, LeaseId, LeaseKind, LeaseState, SessionKey},
};
use serde_json::Value;

const BASH_CARGO_BUILD: &str = include_str!("../fixtures/hook/bash_cargo_build.json");
const FIXTURE_TOOL_USE: &str = "toolu_00000000000000000000test";
/// Longer than the client's own 500 ms, which a stalled CI machine can exceed while allotd is fine.
/// A refused connection still fails at once.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A home with its own allotd port, and the allotd that runs in it.
struct Home {
    dir: PathBuf,
}

impl Home {
    /// A home whose config has `extra` after the port, with allotd started in it.
    fn start(name: &str, extra: &str) -> Self {
        let dir = env::temp_dir().join(format!("allot-auto-{}-{name}", process::id()));
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let paths = Paths::under(&dir);
        fs::create_dir_all(paths.root()).unwrap();
        fs::write(
            paths.config_file(),
            format!("[daemon]\nport = {port}\n{extra}"),
        )
        .unwrap();
        let home = Self { dir };
        // allotd inherits the pipes of a command that captures output, and then the capture
        // never ends: nothing is captured here.
        let started = Command::new(env!("CARGO_BIN_EXE_allot"))
            .args(["daemon", "start"])
            .env(HOME_VAR, &home.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(
            started.success(),
            "allotd did not start (is it built beside allot?): {started}"
        );
        home.wait_for_a_sample();
        home
    }

    /// Waits for allotd's first sample: before it, allotd cannot size a lease and refuses one.
    fn wait_for_a_sample(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.client().snapshot().is_err() {
            assert!(Instant::now() < deadline, "allotd took no sample");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn client(&self) -> BlockingClient {
        let paths = self.paths();
        let config = Config::load(&paths.config_file()).unwrap();
        BlockingClient::new(ClientOptions {
            connect_timeout: CONNECT_TIMEOUT,
            ..ClientOptions::local(&paths, &config, false)
        })
        .unwrap()
    }

    fn paths(&self) -> Paths {
        Paths::under(&self.dir)
    }

    /// Runs a hook the way Claude Code does, as a child of this process, which is its Claude.
    fn hook(&self, event: &str, payload: &str) -> Value {
        finished_hook(self.spawn_hook(&["hook", event], payload))
    }

    /// Starts a hook with `args` and gives it `payload`, without waiting for it.
    fn spawn_hook(&self, args: &[&str], payload: &str) -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_allot"))
            .args(args)
            .env(HOME_VAR, &self.dir)
            .env("CLAUDE_PID", process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        child
    }

    /// Takes the whole machine as another session's exclusive lease, so a lease of [`TIGHT`]'s or
    /// [`TWO_CLASSES`]' classes has to queue until it ends.
    ///
    /// Filling the free RAM instead leaves room again as soon as any other program frees some.
    fn occupy(&self) -> Lease {
        let request = AcquireRequest {
            holder: other_session(),
            profile: ProfileSpec::Custom(JobProfile {
                cores: 0.01,
                ram_mb: 1,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 300,
            }),
            min_cores: None,
            min_ram_mb: None,
            kind: LeaseKind::BenchmarkExclusive,
            label: "the other session's job".into(),
            cwd: None,
            wait_timeout_secs: 20,
            automatic: None,
        };
        let lease = self.client().acquire(&request).unwrap().lease;
        assert_eq!(lease.state, LeaseState::Active, "{lease:?}");
        lease
    }

    /// The queued automatic lease of the fixture session, once there is one.
    fn queued_request(&self) -> Lease {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let queued = self
                .leases()
                .into_iter()
                .find(|lease| lease.state == LeaseState::Queued && lease.automatic.is_some());
            if let Some(lease) = queued {
                return lease;
            }
            assert!(
                Instant::now() < deadline,
                "no request queued: {}",
                self.log()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn lease(&self, id: LeaseId) -> Lease {
        self.leases()
            .into_iter()
            .find(|lease| lease.id == id)
            .expect("the lease is stored")
    }

    /// What allotd logged, for a failure's message.
    fn log(&self) -> String {
        let logs = fs::read_dir(self.paths().root().join("logs")).unwrap();
        logs.filter_map(Result::ok)
            .filter_map(|entry| fs::read_to_string(entry.path()).ok())
            .collect()
    }

    fn leases(&self) -> Vec<Lease> {
        self.client()
            .leases(&LeaseQuery {
                session: None,
                state: None,
            })
            .unwrap_or_else(|error| {
                // The client's error does not say why a connection failed; a plain one does.
                let port = Config::load(&self.paths().config_file())
                    .unwrap()
                    .daemon
                    .port;
                let again = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
                panic!(
                    "{error:?}; connecting again: {again:?}; allotd logged: {}",
                    self.log()
                )
            })
    }
}

/// The output of a hook that has finished, which always exits 0.
fn finished_hook(child: Child) -> Value {
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    if output.stdout.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

/// A session that is not the fixture's, held by this process too.
fn other_session() -> Holder {
    let chain = allot_sampler::current_ancestry().unwrap();
    Holder {
        session: SessionKey("other-session".into()),
        pid: process::id(),
        pid_start_time: chain[0].start_time,
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Only the allotd this home started: its stop record and port are this home's own.
        let _ = Command::new(env!("CARGO_BIN_EXE_allot"))
            .args(["daemon", "stop"])
            .env(HOME_VAR, &self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The command of every test, which the default rules call `cpu_heavy`.
const COMMAND: &str = "cargo build --release";
/// A tiny `cpu_heavy` class, and no headroom held back, so that a machine busy with other work
/// still has room for one lease.
const ROOMY: &str = "[admission]\nheadroom_pct = 0.0\n\n[classes.cpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 1\n";
/// A `cpu_heavy` class above the 256 MB that may run beside an exclusive lease, and exclusive
/// leases that start after a second, however busy the machine is, for [`Home::occupy`].
const TIGHT: &str = "[admission]\nheadroom_pct = 0.0\n\n[benchmark]\nquiet_cpu_pct = 100.0\nquiet_gpu_pct = 100.0\nquiet_secs = 1\nmax_quiet_wait_secs = 1\n\n[classes.cpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 512\n";
/// The hook's registered timeout, as `hooks.json` has it and will pass once released.
const REGISTERED: &str = "330";

/// The PreToolUse payload of the fixture call, for [`COMMAND`].
fn calling() -> Value {
    let mut payload: Value = serde_json::from_str(BASH_CARGO_BUILD).unwrap();
    payload["tool_input"]["command"] = COMMAND.into();
    payload
}

/// The PostToolUse payload of the fixture call.
fn finished() -> String {
    let mut payload = calling();
    payload["hook_event_name"] = "PostToolUse".into();
    payload["tool_response"] = serde_json::json!({"stdout": "", "stderr": ""});
    payload.to_string()
}

fn deny_reason(output: &Value) -> &str {
    assert_eq!(
        output["hookSpecificOutput"]["permissionDecision"], "deny",
        "{output}"
    );
    output["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
}

#[test]
fn test_automatic_lease_is_taken_for_the_call_and_ended_by_the_post_hook() {
    let home = Home::start(
        "room",
        &format!("[hook]\nautomatic_leases = true\n\n{ROOMY}"),
    );

    let pre = home.hook("pre-tool", &calling().to_string());
    assert_eq!(
        pre,
        Value::Null,
        "the command runs with no deny and no note; allotd logged: {}",
        home.log()
    );

    let leases = home.leases();
    assert_eq!(leases.len(), 1, "{leases:?}");
    let lease = &leases[0];
    assert_eq!(lease.state, LeaseState::Active);
    assert_eq!(lease.label, COMMAND);
    assert_eq!(lease.cwd, "E:\\project");
    assert_eq!(lease.holder.pid, process::id());
    let call = lease.automatic.as_ref().expect("the lease is automatic");
    assert_eq!(call.tool_use_id, FIXTURE_TOOL_USE);
    assert_eq!(call.agent_id, None);

    let post = home.hook("post-tool", &finished());
    assert_eq!(
        post,
        Value::Null,
        "an automatic lease is not held after: {post}"
    );
    let leases = home.leases();
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert_ne!(leases[0].state, LeaseState::Active, "{leases:?}");
}

/// The PreToolUse payload of a rerun of [`COMMAND`], which is another call.
fn rerun() -> String {
    let mut payload = calling();
    payload["tool_use_id"] = "toolu_rerun".into();
    payload.to_string()
}

fn waiting(extra: &str) -> Home {
    Home::start(
        "waiting",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 2\n\n{extra}"),
    )
}

#[test]
fn test_no_room_waits_hands_the_request_over_and_the_rerun_takes_it() {
    let home = waiting(TIGHT);
    let blocker = home.occupy();

    // The hook waits for the room that does not come, then blocks the command.
    let started = Instant::now();
    let pre = home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &calling().to_string(),
    );
    let pre = finished_hook(pre);
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "it did not wait"
    );
    let reason = deny_reason(&pre).to_owned();
    let queued = home.queued_request();
    let id = queued.id.0;
    assert!(reason.contains(&format!("lease {id}")), "{reason}");
    assert!(reason.contains(&format!("only lease_id {id}")), "{reason}");
    assert!(reason.contains("do not call release_lease"), "{reason}");
    assert!(queued.bindings.is_empty(), "{queued:?}");
    assert_eq!(
        queued.automatic.as_ref().unwrap().tool_use_id,
        FIXTURE_TOOL_USE
    );

    // Claude's acquire_lease keeps the request alive past the TTL's third heartbeat.
    let client = home.client();
    client.heartbeat(queued.id, &queued.holder.session).unwrap();
    // A light command in between claims nothing.
    let mut light: Value = serde_json::from_str(BASH_CARGO_BUILD).unwrap();
    light["tool_input"]["command"] = "echo hi".into();
    light["tool_use_id"] = "toolu_light".into();
    assert_eq!(home.hook("pre-tool", &light.to_string()), Value::Null);
    assert_eq!(home.lease(queued.id).state, LeaseState::Queued);

    // The room comes back: the lease is granted to nobody's command yet.
    client.release(blocker.id, &blocker.holder.session).unwrap();
    let granted = home.lease(queued.id);
    assert_eq!(granted.state, LeaseState::Active, "{granted:?}");
    assert!(granted.bindings.is_empty(), "{granted:?}");

    // The rerun, a new call, takes it over, and the post hook ends it with the command.
    assert_eq!(home.hook("pre-tool", &rerun()), Value::Null);
    let claimed = home.lease(queued.id);
    assert_eq!(claimed.state, LeaseState::Active);
    assert_eq!(claimed.bindings.len(), 1, "{claimed:?}");
    assert_eq!(
        claimed.automatic.as_ref().unwrap().tool_use_id,
        "toolu_rerun"
    );
    // No second lease was asked for.
    let asked = home
        .leases()
        .iter()
        .filter(|lease| lease.automatic.is_some())
        .count();
    assert_eq!(asked, 1);
    let mut post: Value = serde_json::from_str(&finished()).unwrap();
    post["tool_use_id"] = "toolu_rerun".into();
    assert_eq!(home.hook("post-tool", &post.to_string()), Value::Null);
    assert_eq!(home.lease(queued.id).state, LeaseState::Released);
}

#[test]
fn test_a_hook_registered_with_less_time_never_waits_past_it() {
    let home = Home::start(
        "short",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 60\n\n{TIGHT}"),
    );
    home.occupy();
    // Without --timeout the hook assumes the 10 s of an older registration; with 6 it has 1 s of
    // wait left after the request's own timeout and the margin, with 5 none.
    for (args, within) in [
        (vec!["hook", "pre-tool", "--timeout", "6"], 6),
        (vec!["hook", "pre-tool", "--timeout", "5"], 3),
    ] {
        let started = Instant::now();
        let pre = finished_hook(home.spawn_hook(&args, &calling().to_string()));
        let took = started.elapsed();
        assert!(took < Duration::from_secs(within), "{args:?} took {took:?}");
        assert!(deny_reason(&pre).contains("acquire_lease"), "{pre}");
        let queued = home.queued_request();
        // Make room for the next round: the request is Claude's to wait for.
        home.client()
            .release(queued.id, &queued.holder.session)
            .unwrap();
    }
}

#[test]
fn test_a_request_the_user_removes_while_the_hook_waits_ends_the_command() {
    let home = Home::start(
        "removed",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 30\n\n{TIGHT}"),
    );
    home.occupy();
    let pre = home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &calling().to_string(),
    );
    let queued = home.queued_request();
    home.client().remove(queued.id).unwrap();
    let started = Instant::now();
    let pre = finished_hook(pre);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it kept waiting"
    );
    let reason = deny_reason(&pre);
    assert!(reason.contains("the user removed the request"), "{reason}");
    assert!(!reason.contains("acquire_lease"), "{reason}");
    let ended = home.lease(queued.id);
    assert_eq!(ended.end_cause, Some(EndCause::Removed), "{ended:?}");
}

#[test]
fn test_allotd_stopping_while_the_hook_waits_lets_the_hook_finish() {
    let home = Home::start(
        "stopping",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 30\n\n{TIGHT}"),
    );
    home.occupy();
    let pre = home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &calling().to_string(),
    );
    home.queued_request();
    let stopped = Command::new(env!("CARGO_BIN_EXE_allot"))
        .args(["daemon", "stop"])
        .env(HOME_VAR, &home.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(stopped.success());
    let started = Instant::now();
    // Exit code 0 is asserted: the hook never blocks a command by failing.
    let pre = finished_hook(pre);
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "it kept waiting"
    );
    // Either allotd answered once more, and the command is blocked with its request kept, or the
    // user's stop lets the command through with a note.
    let text = pre.to_string();
    assert!(
        text.contains("acquire_lease") || text.contains("stopped allotd"),
        "{text}"
    );
}

#[test]
fn test_a_hook_killed_while_it_waits_drops_its_request() {
    let home = Home::start(
        "killed",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 30\n\n{TIGHT}"),
    );
    home.occupy();
    let mut pre = home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &calling().to_string(),
    );
    let queued = home.queued_request();
    // Claude Code kills a hook whose call the user cancels.
    pre.kill().unwrap();
    let mut rest = String::new();
    let _ = pre
        .stdout
        .take()
        .map(|mut out| out.read_to_string(&mut rest));
    pre.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let lease = home.lease(queued.id);
        if lease.state == LeaseState::Expired {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "still {:?}: {}",
            lease.state,
            home.log()
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn test_with_the_setting_off_no_lease_is_asked_for() {
    let home = Home::start("off", ROOMY);
    let pre = home.hook("pre-tool", &calling().to_string());
    assert!(deny_reason(&pre).contains("Call acquire_lease"));
    assert!(home.leases().is_empty());
}

// Background, parallel and subagent calls, and the signals that end their leases.

const FIXTURE_SESSION: &str = "00000000-0000-4000-8000-000000000001";

/// The PreToolUse payload of the call `id` of [`COMMAND`], made by `agent` when given.
fn call(id: &str, agent: Option<&str>, background: bool) -> String {
    let mut payload = calling();
    payload["tool_use_id"] = id.into();
    if let Some(agent) = agent {
        payload["agent_id"] = agent.into();
    }
    if background {
        payload["tool_input"]["run_in_background"] = true.into();
    }
    payload.to_string()
}

/// The PostToolUse (or PostToolUseFailure) payload of the call `id`, with the background task its
/// response names, if any.
fn after(id: &str, background: bool, task: Option<&str>, failed: bool) -> String {
    let mut payload: Value = serde_json::from_str(&call(id, None, background)).unwrap();
    payload["hook_event_name"] = if failed {
        "PostToolUseFailure"
    } else {
        "PostToolUse"
    }
    .into();
    payload["tool_response"] = match task {
        Some(task) => serde_json::json!({"stdout": "", "backgroundTaskId": task}),
        None => serde_json::json!({"stdout": ""}),
    };
    payload.to_string()
}

/// The payload of the end signal `event`, with the fields `extra` names.
fn signal(event: &str, extra: Value) -> String {
    let mut payload = extra;
    payload["session_id"] = FIXTURE_SESSION.into();
    payload["hook_event_name"] = event.into();
    payload.to_string()
}

impl Home {
    /// The newest lease taken for the call `id`.
    fn lease_of(&self, id: &str) -> Lease {
        self.leases()
            .into_iter()
            .filter(|lease| {
                lease
                    .automatic
                    .as_ref()
                    .is_some_and(|call| call.tool_use_id == id)
            })
            .max_by_key(|lease| lease.id.0)
            .unwrap_or_else(|| panic!("no lease for {id}: {}", self.log()))
    }

    /// Waits until the lease of call `id` is no longer active, as an end signal needs a moment
    /// to reach allotd's next sample.
    fn ended(&self, id: &str) -> Lease {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let lease = self.lease_of(id);
            if lease.state != LeaseState::Active {
                return lease;
            }
            assert!(
                Instant::now() < deadline,
                "the lease of {id} is still active: {}",
                self.log()
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Gives a signal that must change nothing the time to do so.
    fn settle() {
        thread::sleep(Duration::from_secs(3));
    }

    /// Runs the five end signals' hook, which sits under `prompt`.
    fn signal(&self, event: &str, extra: Value) {
        assert_eq!(self.hook("prompt", &signal(event, extra)), Value::Null);
    }
}

fn on(name: &str) -> Home {
    Home::start(name, &format!("[hook]\nautomatic_leases = true\n\n{ROOMY}"))
}

#[test]
fn test_a_background_command_keeps_its_lease_until_its_turn_ends_without_the_task() {
    let home = on("bg");
    assert_eq!(
        home.hook("pre-tool", &call("toolu_bg", None, true)),
        Value::Null,
        "{}",
        home.log()
    );
    let lease = home.lease_of("toolu_bg");
    assert_eq!(lease.state, LeaseState::Active);

    // The call returns with its command running: the lease stays, and names the task.
    let done = after("toolu_bg", true, Some("bash_1"), false);
    assert_eq!(home.hook("post-tool", &done), Value::Null);
    let lease = home.lease_of("toolu_bg");
    assert_eq!(lease.state, LeaseState::Active);
    assert_eq!(
        lease.automatic.unwrap().background_task_id.as_deref(),
        Some("bash_1")
    );

    // A turn that ends with the task still running leaves the lease alone.
    let running = serde_json::json!({"background_tasks": [{"id": "bash_1", "type": "shell"}]});
    home.signal("Stop", running);
    Home::settle();
    assert_eq!(home.lease_of("toolu_bg").state, LeaseState::Active);

    // Once the list no longer names the task, the lease is over.
    home.signal("Stop", serde_json::json!({"background_tasks": []}));
    assert_eq!(home.ended("toolu_bg").state, LeaseState::Released);
}

#[test]
fn test_a_background_launch_that_failed_ends_its_lease_and_one_with_no_task_waits_for_the_stop() {
    let home = on("bgfail");
    home.hook("pre-tool", &call("toolu_failed", None, true));
    home.hook("pre-tool", &call("toolu_unnamed", None, true));
    // The command never started.
    let failed = after("toolu_failed", true, None, true);
    assert_eq!(home.hook("post-tool", &failed), Value::Null);
    assert_eq!(home.lease_of("toolu_failed").state, LeaseState::Released);
    // It may have started: the response names no task, so only the turn's end settles it.
    let unnamed = after("toolu_unnamed", true, None, false);
    assert_eq!(home.hook("post-tool", &unnamed), Value::Null);
    Home::settle();
    assert_eq!(home.lease_of("toolu_unnamed").state, LeaseState::Active);
    home.signal("Stop", serde_json::json!({"background_tasks": []}));
    home.ended("toolu_unnamed");
}

#[test]
fn test_parallel_calls_each_get_their_own_lease_and_give_it_back_alone() {
    let home = on("parallel");
    for id in ["toolu_a", "toolu_b", "toolu_c"] {
        assert_eq!(
            home.hook("pre-tool", &call(id, None, false)),
            Value::Null,
            "{}",
            home.log()
        );
    }
    let (a, b, c) = (
        home.lease_of("toolu_a"),
        home.lease_of("toolu_b"),
        home.lease_of("toolu_c"),
    );
    assert!(a.id != b.id && b.id != c.id && a.id != c.id);
    assert!(
        [&a, &b, &c]
            .iter()
            .all(|lease| lease.state == LeaseState::Active)
    );

    home.hook("post-tool", &after("toolu_b", false, None, false));
    assert_eq!(home.lease_of("toolu_b").state, LeaseState::Released);
    assert_eq!(home.lease_of("toolu_a").state, LeaseState::Active);
    assert_eq!(home.lease_of("toolu_c").state, LeaseState::Active);
    for id in ["toolu_a", "toolu_c"] {
        home.hook("post-tool", &after(id, false, None, false));
        assert_eq!(home.lease_of(id).state, LeaseState::Released);
    }
}

#[test]
fn test_a_subagents_lease_names_its_agent_and_ends_with_its_own_stop_only() {
    let home = on("sub");
    home.hook("pre-tool", &call("toolu_main", None, false));
    home.hook("pre-tool", &call("toolu_sub1", Some("agent_1"), false));
    home.hook("pre-tool", &call("toolu_sub2", Some("agent_2"), true));
    let agent = |id: &str| home.lease_of(id).automatic.unwrap().agent_id;
    assert_eq!(agent("toolu_main"), None);
    assert_eq!(agent("toolu_sub1").as_deref(), Some("agent_1"));
    assert_eq!(agent("toolu_sub2").as_deref(), Some("agent_2"));

    // Agent 1 stopped: its lease goes, nobody else's.
    home.signal(
        "SubagentStop",
        serde_json::json!({"agent_id": "agent_1", "background_tasks": []}),
    );
    home.ended("toolu_sub1");
    assert_eq!(home.lease_of("toolu_main").state, LeaseState::Active);
    assert_eq!(home.lease_of("toolu_sub2").state, LeaseState::Active);

    // The session's own turn stopped: its lease goes, and the subagent's stays.
    home.signal("Stop", serde_json::json!({"background_tasks": []}));
    home.ended("toolu_main");
    assert_eq!(home.lease_of("toolu_sub2").state, LeaseState::Active);

    // A subagent stop that names no agent cannot be told from the session's own turn.
    home.signal("SubagentStop", serde_json::json!({"background_tasks": []}));
    Home::settle();
    assert_eq!(home.lease_of("toolu_sub2").state, LeaseState::Active);
    home.signal(
        "SubagentStop",
        serde_json::json!({"agent_id": "agent_2", "background_tasks": []}),
    );
    home.ended("toolu_sub2");
}

#[test]
fn test_a_stop_without_the_task_list_ends_nothing() {
    let home = on("nolist");
    home.hook("pre-tool", &call("toolu_main", None, false));
    home.hook("pre-tool", &call("toolu_sub", Some("agent_1"), false));
    home.signal("Stop", serde_json::json!({}));
    home.signal("SubagentStop", serde_json::json!({"agent_id": "agent_1"}));
    Home::settle();
    assert_eq!(home.lease_of("toolu_main").state, LeaseState::Active);
    assert_eq!(home.lease_of("toolu_sub").state, LeaseState::Active);
}

#[test]
fn test_a_denied_call_ends_its_lease_with_the_batch_or_the_denial() {
    let home = on("denied");
    for id in ["toolu_denied", "toolu_auto", "toolu_ran"] {
        home.hook("pre-tool", &call(id, None, false));
    }
    // The call that ran has been ended by its own post hook, and a batch names it again.
    home.hook("post-tool", &after("toolu_ran", false, None, false));
    let batch = serde_json::json!({"tool_calls": [
        {"tool_name": "Read", "tool_use_id": "toolu_read"},
        {"tool_name": "Bash", "tool_use_id": "toolu_denied"},
        {"tool_name": "Bash", "tool_use_id": "toolu_ran"},
    ]});
    home.signal("PostToolBatch", batch);
    assert_eq!(home.ended("toolu_denied").state, LeaseState::Released);
    assert_eq!(home.lease_of("toolu_auto").state, LeaseState::Active);

    home.signal(
        "PermissionDenied",
        serde_json::json!({"tool_name": "Bash", "tool_use_id": "toolu_auto"}),
    );
    assert_eq!(home.ended("toolu_auto").state, LeaseState::Released);
}

#[test]
fn test_an_interrupt_ends_the_sessions_own_leases_and_leaves_a_subagents() {
    let home = on("interrupt");
    home.hook("pre-tool", &call("toolu_main", None, false));
    home.hook("pre-tool", &call("toolu_sub", Some("agent_1"), false));
    home.signal(
        "Interrupt",
        serde_json::json!({"source": "user", "reason": "stop"}),
    );
    home.ended("toolu_main");
    assert_eq!(home.lease_of("toolu_sub").state, LeaseState::Active);
}

#[test]
fn test_with_the_setting_off_the_end_signals_reach_nobody() {
    let home = Home::start("signals-off", ROOMY);
    // A lease as the hook would have taken it before the setting was turned off.
    let call = allot_shared::types::AutomaticCall::new("toolu_main");
    let request = AcquireRequest {
        holder: Holder {
            session: SessionKey(FIXTURE_SESSION.into()),
            ..other_session()
        },
        profile: ProfileSpec::Class(allot_shared::types::JobClass::CpuHeavy),
        min_cores: None,
        min_ram_mb: None,
        kind: LeaseKind::Normal,
        label: COMMAND.into(),
        cwd: None,
        wait_timeout_secs: 0,
        automatic: Some(call),
    };
    home.client().acquire(&request).unwrap();
    home.signal("Interrupt", serde_json::json!({}));
    home.signal("Stop", serde_json::json!({"background_tasks": []}));
    Home::settle();
    assert_eq!(home.lease_of("toolu_main").state, LeaseState::Active);
}

/// [`TIGHT`] with a `gpu_heavy` class of the same size, and the two rules that make
/// `cargo build` the first and `cargo doc` the second.
const TWO_CLASSES: &str = "[admission]\nheadroom_pct = 0.0\n\n[benchmark]\nquiet_cpu_pct = 100.0\nquiet_gpu_pct = 100.0\nquiet_secs = 1\nmax_quiet_wait_secs = 1\n\n[classes.cpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 512\n\n[classes.gpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 512\n\n[[classifier.rules]]\nprogram = \"cargo\"\nargs = [\"build\"]\nclass = \"cpu_heavy\"\n\n[[classifier.rules]]\nprogram = \"cargo\"\nargs = [\"doc\"]\nclass = \"gpu_heavy\"\n";

#[test]
fn test_a_rerun_takes_over_only_the_lease_its_own_agent_was_handed() {
    let home = Home::start(
        "claims",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 2\n\n{TWO_CLASSES}"),
    );
    // Room for no lease until the blocker goes, and then for the three this test needs.
    let blocker = home.occupy();

    let main = finished_hook(home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &call("toolu_main", None, false),
    ));
    assert!(deny_reason(&main).contains("only lease_id"), "{main}");
    let main_lease = home.lease_of("toolu_main");
    assert_eq!(main_lease.state, LeaseState::Queued);
    // The batch that holds the blocked call does not touch its handed-over lease.
    let batch =
        serde_json::json!({"tool_calls": [{"tool_name": "Bash", "tool_use_id": "toolu_main"}]});
    home.signal("PostToolBatch", batch);

    // A subagent's call of the same class is not the session's own: it asks for a lease of its
    // own and is handed it.
    let sub = finished_hook(home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &call("toolu_sub", Some("agent_1"), false),
    ));
    let sub_reason = deny_reason(&sub);
    let sub_lease = home.lease_of("toolu_sub");
    assert_ne!(sub_lease.id, main_lease.id);
    assert_eq!(
        sub_lease.automatic.as_ref().unwrap().agent_id.as_deref(),
        Some("agent_1")
    );
    assert!(
        sub_reason.contains(&format!("lease_id {}", sub_lease.id.0)),
        "{sub_reason}"
    );

    // Room for both: nobody's call runs yet.
    let client = home.client();
    client.release(blocker.id, &blocker.holder.session).unwrap();
    assert_eq!(home.lease(main_lease.id).state, LeaseState::Active);
    assert_eq!(home.lease(sub_lease.id).state, LeaseState::Active);

    // Another subagent's call takes neither, and gets its own.
    assert_eq!(
        home.hook("pre-tool", &call("toolu_other", Some("agent_2"), false)),
        Value::Null,
        "{}",
        home.log()
    );
    let other = home.lease_of("toolu_other");
    assert!(other.id != main_lease.id && other.id != sub_lease.id);
    assert!(home.lease(main_lease.id).bindings.is_empty());
    assert!(home.lease(sub_lease.id).bindings.is_empty());

    // Each agent's rerun claims its own lease.
    assert_eq!(
        home.hook("pre-tool", &call("toolu_sub_again", Some("agent_1"), false)),
        Value::Null
    );
    assert_eq!(
        home.hook("pre-tool", &call("toolu_main_again", None, false)),
        Value::Null
    );
    let sub_claimed = home.lease(sub_lease.id);
    assert_eq!(
        sub_claimed.automatic.unwrap().tool_use_id,
        "toolu_sub_again"
    );
    let main_claimed = home.lease(main_lease.id);
    assert_eq!(
        main_claimed.automatic.unwrap().tool_use_id,
        "toolu_main_again"
    );
    // No further lease was asked for.
    let asked = home
        .leases()
        .iter()
        .filter(|lease| lease.automatic.is_some())
        .count();
    assert_eq!(asked, 3);

    // The subagent's command ends: only its lease does.
    home.hook("post-tool", &after("toolu_sub_again", false, None, false));
    assert_eq!(home.lease(sub_lease.id).state, LeaseState::Released);
    assert_eq!(home.lease(main_lease.id).state, LeaseState::Active);
}

#[test]
fn test_a_call_does_not_wait_for_room_its_own_agent_cannot_free() {
    // A wait that would stall the reply for two minutes if the hook took it.
    let home = Home::start(
        "no-wait",
        &format!("[hook]\nautomatic_leases = true\nwait_secs = 120\n\n{TWO_CLASSES}"),
    );
    home.occupy();
    // The session's own earlier call was blocked, and its lease waits for the rerun, which comes
    // only after this reply. It is a `cpu_heavy` one, so the command below does not claim it.
    let earlier = AcquireRequest {
        holder: Holder {
            session: SessionKey(FIXTURE_SESSION.into()),
            ..other_session()
        },
        profile: ProfileSpec::Class(allot_shared::types::JobClass::CpuHeavy),
        min_cores: None,
        min_ram_mb: None,
        kind: LeaseKind::Normal,
        label: COMMAND.into(),
        cwd: None,
        wait_timeout_secs: 0,
        automatic: Some(allot_shared::types::AutomaticCall::new("toolu_earlier")),
    };
    let earlier = home.client().acquire(&earlier).unwrap().lease;
    assert_eq!(earlier.state, LeaseState::Queued, "{earlier:?}");

    // A `gpu_heavy` command needs room that nobody frees before then.
    let mut payload = calling();
    payload["tool_use_id"] = "toolu_doc".into();
    payload["tool_input"]["command"] = "cargo doc".into();
    let started = Instant::now();
    let pre = finished_hook(home.spawn_hook(
        &["hook", "pre-tool", "--timeout", REGISTERED],
        &payload.to_string(),
    ));
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "the hook waited for room that its own turn holds"
    );
    let doc = home.lease_of("toolu_doc");
    assert_eq!(doc.state, LeaseState::Queued, "{doc:?}");
    assert!(deny_reason(&pre).contains("only lease_id"), "{pre}");
}
