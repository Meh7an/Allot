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
    net::{Ipv4Addr, TcpListener},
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
        BlockingClient::new(ClientOptions::local(&paths, &config, false)).unwrap()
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

    /// Takes the room a lease of [`COMMAND`] needs, as another session's own lease: all but about a
    /// gigabyte of the free RAM, with [`TIGHT`]'s class asking for two.
    ///
    /// Free is what admission counts: macOS reports memory it can reclaim as used, and a lease
    /// may have that too.
    fn occupy(&self) -> Lease {
        let memory = self.client().snapshot().unwrap().memory;
        let free = memory.available_mb + memory.reclaimable_mb;
        assert!(free > 3_072, "the machine has no RAM to spare: {free} MB");
        let request = AcquireRequest {
            holder: other_session(),
            profile: ProfileSpec::Custom(JobProfile {
                cores: 0.01,
                ram_mb: free - 1_024,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 300,
            }),
            min_cores: None,
            min_ram_mb: None,
            kind: LeaseKind::Normal,
            label: "the other session's job".into(),
            cwd: None,
            wait_timeout_secs: 5,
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
            .unwrap()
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
/// A `cpu_heavy` class that needs 2 GB, with a short wait, so [`Home::occupy`] leaves no room for
/// it.
const TIGHT: &str = "[admission]\nheadroom_pct = 0.0\n\n[classes.cpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 2048\n";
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

#[test]
fn test_a_background_command_is_denied_as_before() {
    let home = Home::start(
        "background",
        &format!("[hook]\nautomatic_leases = true\n\n{ROOMY}"),
    );
    let mut payload = calling();
    payload["tool_input"]["run_in_background"] = true.into();
    let pre = home.hook("pre-tool", &payload.to_string());
    assert!(deny_reason(&pre).contains("Call acquire_lease"));
    assert!(home.leases().is_empty());
}
