//! End-to-end tests of automatic leases: the hooks' reports over HTTP, a hook killed while it
//! waits, a restart, and the history a lease leaves, with a fake sampler whose processes each
//! test controls.

mod common;

use std::time::{Duration, Instant};

use allot_core::{sampler::RawProcess, shell::CommandShell};
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, BindRequest, CallEndedRequest, CallNotStartedRequest,
        GuardRequest, LeasesResponse, ProfileSpec, ReleaseResponse, StopRequest, WaitRequest,
    },
    config::Config,
    types::{
        AutomaticCall, BoundProcess, EndCause, Holder, JobClass, JobProfile, JobRun, Lease,
        LeaseId, LeaseKind, LeaseState, SessionKey,
    },
    ui::UiState,
};
use allotd::db::repo;
use common::{ALICE_PID, Daemon, alice, bob, eventually, process, send};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};

const CWD: &str = "/work/app";
const COMMAND: &str = "cargo build";

/// A request of the hook for the call `tool_use_id`, for a job on `cores` that cannot start on
/// fewer.
fn request(holder: Holder, tool_use_id: &str, cores: f32) -> AcquireRequest {
    AcquireRequest {
        holder,
        profile: ProfileSpec::Custom(JobProfile {
            cores,
            ram_mb: 100,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 300,
        }),
        kind: LeaseKind::Normal,
        min_cores: Some(cores),
        min_ram_mb: None,
        label: COMMAND.into(),
        cwd: Some(CWD.into()),
        wait_timeout_secs: 0,
        automatic: Some(AutomaticCall::new(tool_use_id)),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A command shell of alice that starts now.
fn shell(pid: u32) -> RawProcess {
    RawProcess {
        parent_pid: Some(ALICE_PID),
        name: "bash.exe".into(),
        shell: Some(CommandShell::Fresh),
        ..process(pid, now_secs())
    }
}

/// What the hooks and the tests ask of the daemon.
impl Daemon {
    fn acquire(&self, request: &AcquireRequest) -> RequestBuilder {
        self.post("/leases").json(request)
    }

    async fn acquired(&self, request: &AcquireRequest) -> Lease {
        let response = send(self.acquire(request)).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json::<AcquireResponse>().await.unwrap().lease
    }

    async fn report(&self, path: &str, body: Value) {
        let response = send(self.post(path).json(&body)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{path}");
    }

    async fn call_ended(&self, tool_use_id: &str, task: Option<&str>) {
        let request = CallEndedRequest {
            session: alice().session,
            tool_use_id: tool_use_id.into(),
            background_task_id: task.map(str::to_owned),
        };
        self.report("/calls/ended", json!(request)).await;
    }

    async fn call_not_started(&self, tool_use_id: Option<&str>) {
        let request = CallNotStartedRequest {
            session: alice().session,
            tool_use_id: tool_use_id.map(str::to_owned),
        };
        self.report("/calls/not-started", json!(request)).await;
    }

    async fn stopped(&self, agent_id: Option<&str>, tasks: &[&str]) {
        let request = StopRequest {
            session: alice().session,
            agent_id: agent_id.map(str::to_owned),
            background_task_ids: tasks.iter().map(|&task| task.to_owned()).collect(),
        };
        self.report("/calls/stopped", json!(request)).await;
    }

    async fn bind(&self, id: LeaseId, tool_use_id: &str) -> Response {
        let path = format!("/leases/{}/bind?session=alice", id.0);
        let request = BindRequest {
            tool_use_id: tool_use_id.into(),
            command: Some(COMMAND.into()),
        };
        send(self.post(&path).json(&request)).await
    }

    async fn lease(&self, id: LeaseId) -> Lease {
        let response = self.get("/leases").await;
        let leases = response.json::<LeasesResponse>().await.unwrap().leases;
        leases.into_iter().find(|lease| lease.id == id).unwrap()
    }

    async fn is_active(&self, id: LeaseId) -> bool {
        self.lease(id).await.state == LeaseState::Active
    }

    async fn root(&self, id: LeaseId) -> Option<u32> {
        let lease = self.lease(id).await;
        lease.bindings.first()?.root.map(|root| root.pid)
    }

    fn run(&self, process: RawProcess) {
        self.machine.lock().unwrap().processes.push(process);
    }

    fn exit(&self, pid: u32) {
        let mut machine = self.machine.lock().unwrap();
        machine.processes.retain(|process| process.pid != pid);
    }

    /// Waits for two samples, so whatever the daemon was told has had its effect.
    async fn settle(&self) {
        let now_ms = i64::try_from(now_secs() * 1_000).unwrap();
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        self.wait_for_samples_after(now_ms, 2).await;
    }

    /// The history rows, newest first.
    fn runs(&self) -> Vec<JobRun> {
        repo::latest_job_runs(&mut self.db(), 10).unwrap()
    }
}

#[tokio::test]
async fn test_grant_reports_the_call_and_the_call_end_releases_the_lease_with_its_run() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquired(&request(alice(), "toolu_a", 1.0)).await;
    assert_eq!(lease.state, LeaseState::Active);
    assert_eq!(lease.bindings.len(), 1);
    assert_eq!(lease.bindings[0].tool_use_id, "toolu_a");
    assert_eq!(Some(lease.bindings[0].bound_at_ms), lease.granted_at_ms);

    daemon.run(shell(9_001));
    eventually("the command's process", || async {
        daemon.root(lease.id).await == Some(9_001)
    })
    .await;
    daemon.call_ended("toolu_other", None).await;
    assert!(daemon.is_active(lease.id).await);
    daemon.call_ended("toolu_a", None).await;

    let ended = daemon.lease(lease.id).await;
    assert_eq!(ended.state, LeaseState::Released);
    assert_eq!(ended.end_cause, Some(EndCause::Released));
    let runs = daemon.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].lease_id, Some(lease.id));
    assert_eq!(
        (runs[0].command.as_str(), runs[0].cwd.as_str()),
        (COMMAND, CWD)
    );
    assert_eq!(runs[0].end_cause, Some(EndCause::Released));
    daemon.stop().await;
}

#[tokio::test]
async fn test_release_of_a_lease_that_ended_says_so_and_is_no_error() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquired(&request(alice(), "toolu_a", 1.0)).await;
    daemon.call_ended("toolu_a", None).await;
    let path = format!("/leases/{}?session=alice", lease.id.0);
    let response = daemon.delete(&path).await;
    assert_eq!(response.status(), StatusCode::OK);
    let released: ReleaseResponse = response.json().await.unwrap();
    assert!(released.already_ended);
    assert_eq!(released.lease.end_cause, Some(EndCause::Released));
    assert_eq!(released.run, None);

    // Released in time, it says nothing of the kind.
    let lease = daemon.acquired(&request(alice(), "toolu_b", 1.0)).await;
    let path = format!("/leases/{}?session=alice", lease.id.0);
    let released: ReleaseResponse = daemon.delete(&path).await.json().await.unwrap();
    assert!(!released.already_ended);
    daemon.stop().await;
}

#[tokio::test]
async fn test_denied_and_interrupted_calls_end_without_a_run() {
    let daemon = Daemon::start().await;
    let denied = daemon.acquired(&request(alice(), "toolu_a", 1.0)).await;
    daemon.settle().await;
    daemon.call_not_started(Some("toolu_a")).await;
    assert_eq!(daemon.lease(denied.id).await.state, LeaseState::Released);

    let interrupted = daemon.acquired(&request(alice(), "toolu_b", 1.0)).await;
    let mut subagent = request(alice(), "toolu_c", 1.0);
    subagent.automatic.as_mut().unwrap().agent_id = Some("agent_1".into());
    let subagent = daemon.acquired(&subagent).await;
    let other_session = daemon.acquired(&request(bob(), "toolu_d", 1.0)).await;
    daemon.call_not_started(None).await;
    eventually("the interrupted call's lease to end", || async {
        !daemon.is_active(interrupted.id).await
    })
    .await;
    assert!(daemon.is_active(subagent.id).await);
    assert!(daemon.is_active(other_session.id).await);
    daemon.stopped(Some("agent_1"), &[]).await;
    eventually("the subagent's lease to end", || async {
        !daemon.is_active(subagent.id).await
    })
    .await;
    assert!(daemon.runs().is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn test_background_command_keeps_its_lease_over_a_stop_and_a_restart() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquired(&request(alice(), "toolu_a", 1.0)).await;
    daemon.call_ended("toolu_a", Some("bash_1")).await;
    daemon.run(shell(9_001));
    eventually("the command's process", || async {
        daemon.root(lease.id).await == Some(9_001)
    })
    .await;
    let call = daemon.lease(lease.id).await.automatic.unwrap();
    assert_eq!(call.background_task_id.as_deref(), Some("bash_1"));
    // PostToolBatch names every call of the batch, this one too.
    daemon.call_not_started(Some("toolu_a")).await;
    daemon.stopped(None, &["bash_1"]).await;
    daemon.settle().await;
    assert!(daemon.is_active(lease.id).await);

    let daemon = daemon.restart().await;
    daemon.settle().await;
    let restored = daemon.lease(lease.id).await;
    assert_eq!(restored.state, LeaseState::Active);
    assert_eq!(restored.automatic, Some(call));
    assert_eq!(restored.bindings[0].root.unwrap().pid, 9_001);

    daemon.exit(9_001);
    let deadline = Instant::now() + Duration::from_secs(20);
    while daemon.is_active(lease.id).await {
        assert!(Instant::now() < deadline, "the lease outlived its command");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let ended = daemon.lease(lease.id).await;
    assert_eq!(ended.end_cause, Some(EndCause::Released));
    daemon.stop().await;
}

#[tokio::test]
async fn test_lease_needs_no_heartbeat_once_active_but_a_queued_one_does() {
    let mut config = Config::default();
    config.leases.heartbeat_ttl_secs = 10;
    let daemon = Daemon::start_with(config, |_| {}).await;
    let active = daemon.acquired(&request(alice(), "toolu_a", 10.0)).await;
    let queued = daemon.acquired(&request(alice(), "toolu_b", 10.0)).await;
    assert_eq!(queued.state, LeaseState::Queued);
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert!(daemon.is_active(active.id).await);
    let queued = daemon.lease(queued.id).await;
    assert_eq!(queued.end_cause, Some(EndCause::Expired));
    daemon.stop().await;
}

#[tokio::test]
async fn test_request_of_a_killed_hook_is_dropped() {
    let daemon = Daemon::start().await;
    let running = daemon.acquired(&request(bob(), "toolu_bob", 10.0)).await;
    let mut waiting = request(alice(), "toolu_a", 10.0);
    waiting.wait_timeout_secs = 60;
    let cut = daemon
        .acquire(&waiting)
        .timeout(Duration::from_millis(500))
        .send()
        .await;
    assert!(cut.unwrap_err().is_timeout());
    let dropped = LeaseId(running.id.0 + 1);
    eventually("the dead hook's request to end", || async {
        daemon.lease(dropped).await.end_cause == Some(EndCause::Expired)
    })
    .await;
    assert_eq!(daemon.lease(dropped).await.granted_at_ms, None);

    // An explicit request whose client goes away keeps its place, as it always did.
    waiting.automatic = None;
    let cut = daemon
        .acquire(&waiting)
        .timeout(Duration::from_millis(500))
        .send()
        .await;
    assert!(cut.unwrap_err().is_timeout());
    daemon.settle().await;
    let explicit = daemon.lease(LeaseId(dropped.0 + 1)).await;
    assert_eq!(explicit.state, LeaseState::Queued);
    daemon.stop().await;
}

#[tokio::test]
async fn test_request_whose_wait_ran_out_is_taken_over_by_the_rerun() {
    let daemon = Daemon::start().await;
    let running = daemon.acquired(&request(bob(), "toolu_bob", 10.0)).await;
    let mut waiting = request(alice(), "toolu_a", 10.0);
    waiting.wait_timeout_secs = 1;
    let queued = daemon.acquired(&waiting).await;
    assert_eq!(queued.state, LeaseState::Queued);
    // The hook blocks the call, which Claude Code then reports as never started.
    daemon.call_not_started(Some("toolu_a")).await;
    let refused = daemon.bind(queued.id, "toolu_rerun").await;
    assert_eq!(refused.status(), StatusCode::CONFLICT, "still queued");

    // Claude waits for it with acquire_lease, and the running job ends.
    let path = format!("/leases/{}/wait?session=alice", queued.id.0);
    let wait = send(daemon.post(&path).json(&WaitRequest {
        wait_timeout_secs: 30,
    }));
    let end = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let request = CallEndedRequest {
            session: SessionKey("bob".into()),
            tool_use_id: "toolu_bob".into(),
            background_task_id: None,
        };
        daemon.report("/calls/ended", json!(request)).await;
    };
    let (response, ()) = tokio::join!(wait, end);
    let granted = response.json::<AcquireResponse>().await.unwrap().lease;
    assert_eq!(granted.state, LeaseState::Active);
    assert!(granted.bindings.is_empty());
    assert!(!daemon.is_active(running.id).await);

    let claimed = daemon.bind(queued.id, "toolu_rerun").await;
    assert_eq!(claimed.status(), StatusCode::NO_CONTENT);
    let lease = daemon.lease(queued.id).await;
    assert_eq!(lease.automatic.unwrap().tool_use_id, "toolu_rerun");
    assert_eq!(lease.bindings[0].tool_use_id, "toolu_rerun");
    let another = daemon.bind(queued.id, "toolu_another").await;
    assert_eq!(another.status(), StatusCode::CONFLICT);
    daemon.call_ended("toolu_rerun", None).await;
    assert!(!daemon.is_active(queued.id).await);
    daemon.stop().await;
}

#[tokio::test]
async fn test_guard_is_refused_by_an_automatic_lease() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquired(&request(alice(), "toolu_a", 1.0)).await;
    let guard = GuardRequest {
        process: BoundProcess {
            pid: 31_000,
            start_time: 1_000,
        },
        session: Some(alice().session),
        holder_pid: None,
        command: None,
    };
    let path = format!("/leases/{}/guard", lease.id.0);
    let response = send(daemon.post(&path).json(&guard)).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let reason = response.text().await.unwrap();
    assert!(reason.contains("only its own tool call"), "{reason}");
    daemon.stop().await;
}

#[tokio::test]
async fn test_class_core_minimum_applies_and_its_ram_minimum_does_not() {
    let mut config = Config::default();
    config.classes.cpu_heavy.min_ram_mb = Some(1_024);
    let min_cores = config.classes.cpu_heavy.minimum();
    let daemon = Daemon::start_with(config, |_| {}).await;
    let mut automatic = request(alice(), "toolu_a", 1.0);
    automatic.profile = ProfileSpec::Class(JobClass::CpuHeavy);
    automatic.min_cores = None;
    let lease = daemon.acquired(&automatic).await;
    assert_eq!(lease.min_cores, Some(min_cores));
    assert_eq!(lease.min_ram_mb, None);

    let mut explicit = automatic.clone();
    explicit.holder = bob();
    explicit.automatic = None;
    assert_eq!(daemon.acquired(&explicit).await.min_ram_mb, Some(1_024));

    let mut named = automatic.clone();
    named.min_ram_mb = Some(512);
    let mut blank_agent = automatic;
    blank_agent.automatic.as_mut().unwrap().agent_id = Some(" ".into());
    for refused in [named, blank_agent] {
        let response = send(daemon.acquire(&refused)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    daemon.stop().await;
}

#[tokio::test]
async fn test_reports_leave_an_explicit_lease_of_the_session_alone() {
    let daemon = Daemon::start().await;
    let mut explicit = request(alice(), "unused", 1.0);
    explicit.automatic = None;
    let lease = daemon.acquired(&explicit).await;
    assert!(lease.bindings.is_empty());
    let bound = daemon.bind(lease.id, "toolu_a").await;
    assert_eq!(bound.status(), StatusCode::NO_CONTENT);
    daemon.call_ended("toolu_a", Some("bash_1")).await;
    daemon.call_not_started(Some("toolu_a")).await;
    daemon.call_not_started(None).await;
    daemon.stopped(None, &[]).await;
    daemon.call_ended("toolu_a", None).await;
    daemon.settle().await;
    assert!(daemon.is_active(lease.id).await);
    daemon.stop().await;
}

#[tokio::test]
async fn test_ui_state_carries_the_automatic_call_on_active_and_queued_leases() {
    let daemon = Daemon::start().await;
    let active = daemon.acquired(&request(alice(), "toolu_a", 10.0)).await;
    let queued = daemon.acquired(&request(alice(), "toolu_b", 10.0)).await;
    assert_eq!(queued.state, LeaseState::Queued);
    let response = daemon.get("/ui/state").await;
    assert_eq!(response.status(), StatusCode::OK);
    let raw = response.json::<Value>().await.unwrap();
    let state: UiState = serde_json::from_value(raw.clone()).unwrap();

    let running = state.active.iter().find(|job| job.lease.id == active.id);
    let running = running.expect("the active lease is listed");
    assert_eq!(
        running
            .lease
            .automatic
            .as_ref()
            .map(|call| call.tool_use_id.as_str()),
        Some("toolu_a")
    );
    let waiting = state.queue.iter().find(|job| job.lease.id == queued.id);
    let waiting = waiting.expect("the queued lease is listed");
    assert_eq!(
        waiting
            .lease
            .automatic
            .as_ref()
            .map(|call| call.tool_use_id.as_str()),
        Some("toolu_b")
    );
    // Both panels' mark reads `lease.automatic` on the job's own lease: no second field.
    assert_eq!(
        raw["active"][0]["lease"]["automatic"]["tool_use_id"],
        "toolu_a"
    );
    assert!(raw["active"][0].get("automatic").is_none());
    daemon.stop().await;
}

#[tokio::test]
async fn test_ui_state_of_an_explicit_lease_has_no_automatic_key() {
    let daemon = Daemon::start().await;
    let mut explicit = request(alice(), "unused", 1.0);
    explicit.automatic = None;
    daemon.acquired(&explicit).await;
    let raw = daemon.get("/ui/state").await.json::<Value>().await.unwrap();

    assert!(raw["active"][0]["lease"].get("automatic").is_none());
    daemon.stop().await;
}
