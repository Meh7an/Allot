//! Runs the built `allot hook pre-tool` and `post-tool` against a real allotd in a throwaway
//! home, with `hook.automatic_leases` on and off: a heavy command gets a lease tied to its tool
//! call, the post hook ends it, and a command that does not fit is denied with nothing left
//! queued.
//!
//! The daemon is the `allotd` the workspace build leaves beside `allot` (`cargo test
//! --workspace` builds it), started and stopped through `allot daemon`, so these tests never
//! touch the installed one. The test process is the Claude Code process the hook finds, through
//! `CLAUDE_PID`.

use std::{
    env, fs,
    io::Write,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::{self, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use allot_client::{BlockingClient, ClientOptions};
use allot_shared::{
    api::LeaseQuery,
    config::Config,
    paths::Paths,
    platform::HOME_VAR,
    types::{Lease, LeaseState},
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
        let mut child = Command::new(env!("CARGO_BIN_EXE_allot"))
            .args(["hook", event])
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
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        if output.stdout.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&output.stdout).unwrap()
        }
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
/// A `cpu_heavy` class no machine has the RAM for.
const CROWDED: &str = "[classes.cpu_heavy]\ncores = 0.01\nmin_cores = 0.01\nram_mb = 100000000\n";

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

#[test]
fn test_no_room_denies_as_before_and_leaves_nothing_queued() {
    let home = Home::start(
        "crowded",
        &format!("[hook]\nautomatic_leases = true\n\n{CROWDED}"),
    );
    let pre = home.hook("pre-tool", &calling().to_string());
    let reason = deny_reason(&pre);
    assert!(reason.contains("Call acquire_lease"), "{reason}");
    for lease in home.leases() {
        assert!(
            !matches!(lease.state, LeaseState::Queued | LeaseState::Active),
            "{lease:?}"
        );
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
