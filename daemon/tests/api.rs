//! End-to-end tests: the real router and ledger over a temp database, with a fake sampler
//! whose machine state each test controls.

mod common;

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::{
    env, fs,
    path::PathBuf,
    process::{self, Child, Command, ExitStatus, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use allot_core::{sampler::RawProcess, shell::CommandShell};
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, AnswerResponse, BenchmarkProgress, BindRequest,
        CallEndedRequest, CanFitRequest, DeliveredResponse, GuardRequest, HealthResponse,
        HeartbeatResponse, HistoryResponse, HistoryRunsResponse, KillResponse, LeasesResponse,
        NoticesResponse, ProfileSpec, RegisterSessionRequest, ReleaseResponse, RemoveResponse,
        SessionNoticesResponse, SessionsResponse, Verdict, WaitRequest,
    },
    config::Config,
    platform::CLI_EXE,
    types::{
        AutomaticCall, BoundProcess, EndCause, GapCause, Holder, JobClass, JobProfile, Lease,
        LeaseBinding, LeaseId, LeaseKind, LeaseResize, LeaseState, NoticeId, PressureLevel,
        ResizeCause, ResizeHold, ResourceUsage, SessionKey, Snapshot,
    },
    ui::{Notice, NoticeKind, SessionNotice, UiState},
};
use allotd::db::{
    open_pool,
    repo::{self, LeaseDraft},
};
use common::{
    ALICE_PID, BOB_PID, CAROL_PID, Daemon, TOKEN, alice, bob, eventually, holder, process, send,
};
use diesel::sqlite::SqliteConnection;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde_json::Value;
use tokio::task::JoinHandle;

/// Lease requests, the share of the harness only these tests use.
impl Daemon {
    async fn acquire(&self, holder: Holder, profile: ProfileSpec, wait_secs: u64) -> Response {
        send(self.acquire_request(holder, profile, wait_secs)).await
    }

    fn acquire_request(
        &self,
        holder: Holder,
        profile: ProfileSpec,
        wait_secs: u64,
    ) -> RequestBuilder {
        let request = AcquireRequest {
            holder,
            profile,
            kind: LeaseKind::Normal,
            min_cores: None,
            min_ram_mb: None,
            label: "cargo build".into(),
            cwd: None,
            wait_timeout_secs: wait_secs,
            automatic: None,
        };
        self.post("/leases").json(&request)
    }

    async fn acquire_build(&self, holder: Holder, wait_secs: u64) -> AcquireResponse {
        let response = send(self.build_request(holder, wait_secs)).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    /// A `cpu_heavy` build that cannot start on fewer than its 8 cores, so a second one
    /// queues behind the first instead of starting shrunk.
    fn build_request(&self, holder: Holder, wait_secs: u64) -> RequestBuilder {
        let request = AcquireRequest {
            holder,
            profile: ProfileSpec::Class(JobClass::CpuHeavy),
            kind: LeaseKind::Normal,
            min_cores: Some(8.0),
            min_ram_mb: None,
            label: "cargo build".into(),
            cwd: None,
            wait_timeout_secs: wait_secs,
            automatic: None,
        };
        self.post("/leases").json(&request)
    }

    /// A one-core benchmark, small enough to fit beside any background load.
    async fn acquire_benchmark(&self, holder: Holder, wait_secs: u64) -> AcquireResponse {
        let request = AcquireRequest {
            holder,
            profile: ProfileSpec::Custom(JobProfile {
                cores: 1.0,
                ram_mb: 100,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 30,
            }),
            kind: LeaseKind::BenchmarkExclusive,
            min_cores: None,
            min_ram_mb: None,
            label: "cargo bench".into(),
            cwd: None,
            wait_timeout_secs: wait_secs,
            automatic: None,
        };
        let response = send(self.post("/leases").json(&request)).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    async fn wait(&self, id: LeaseId, session: &str, wait_secs: u64) -> Response {
        let path = format!("/leases/{}/wait?session={session}", id.0);
        let request = WaitRequest {
            wait_timeout_secs: wait_secs,
        };
        send(self.post(&path).json(&request)).await
    }

    async fn release_response(&self, id: LeaseId, session: &str) -> ReleaseResponse {
        let response = self.release(id, session).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    async fn heartbeat(&self, id: LeaseId, session: &str) -> Response {
        let path = format!("/leases/{}/heartbeat?session={session}", id.0);
        send(self.post(&path)).await
    }

    async fn heartbeat_state(&self, id: LeaseId, session: &str) -> LeaseState {
        let response = self.heartbeat(id, session).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json::<HeartbeatResponse>().await.unwrap().state
    }

    async fn release(&self, id: LeaseId, session: &str) -> Response {
        let path = format!("/leases/{}?session={session}", id.0);
        self.delete(&path).await
    }

    async fn leases(&self, query: &str) -> Vec<Lease> {
        let response = self.get(&format!("/leases{query}")).await;
        response.json::<LeasesResponse>().await.unwrap().leases
    }
}

#[tokio::test]
async fn test_health_is_open_and_every_other_route_needs_the_token() {
    let daemon = Daemon::start().await;
    let health = daemon
        .client
        .get(daemon.url("/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let health: HealthResponse = health.json().await.unwrap();
    assert_eq!(health.pid, process::id());

    let anonymous = daemon
        .client
        .get(daemon.url("/snapshot"))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    let wrong = daemon.client.get(daemon.url("/leases")).bearer_auth("nope");
    assert_eq!(
        wrong.send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_a_token_file_replaced_while_allotd_runs_holds_the_token() {
    let daemon = Daemon::start().await;
    std::fs::write(daemon.dir.path().join("token"), "fresh-token\n").unwrap();
    let with = |token: &'static str| {
        let request = daemon.client.get(daemon.url("/leases")).bearer_auth(token);
        async move { request.send().await.unwrap().status() }
    };
    // A panel that read the new file gets in; the old token no longer does.
    assert_eq!(with("fresh-token").await, StatusCode::OK);
    assert_eq!(with(TOKEN).await, StatusCode::UNAUTHORIZED);
    daemon.stop().await;
}

#[tokio::test]
async fn test_requests_for_another_host_are_refused_even_on_health() {
    let daemon = Daemon::start().await;
    let port = daemon.port();
    let status_for = |host: String| {
        let request = daemon
            .client
            .get(daemon.url("/health"))
            .header("Host", host);
        async move { request.send().await.unwrap().status() }
    };
    // A page that rebound its own name to 127.0.0.1 still sends that name.
    assert_eq!(
        status_for(format!("evil.example:{port}")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        status_for("127.0.0.1:1".to_owned()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        status_for(format!("localhost:{port}")).await,
        StatusCode::OK
    );
    assert_eq!(
        status_for(format!("127.0.0.1:{port}")).await,
        StatusCode::OK
    );
    let snapshot = daemon
        .client
        .get(daemon.url("/snapshot"))
        .bearer_auth("nope")
        .header("Host", format!("evil.example:{port}"));
    assert_eq!(
        snapshot.send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_snapshot_lists_registered_live_sessions_only() {
    let daemon = Daemon::start().await;
    let snapshot: Snapshot = daemon.get("/snapshot").await.json().await.unwrap();
    assert_eq!(snapshot.cpu.logical_cores, 16);

    for holder in [alice(), holder("ghost", 9_999, 1)] {
        let request = RegisterSessionRequest { holder };
        let response = send(daemon.post("/sessions").json(&request)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
    eventually("alice in /sessions", || async {
        let sessions: SessionsResponse = daemon.get("/sessions").await.json().await.unwrap();
        let keys: Vec<_> = sessions
            .sessions
            .iter()
            .map(|s| s.holder.session.0.clone())
            .collect();
        keys == ["alice"]
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn test_session_registered_after_the_last_sample_stays_until_a_later_one_lacks_it() {
    let daemon = Daemon::start().await;
    let request = RegisterSessionRequest {
        holder: holder("carol", CAROL_PID, 300),
    };
    let response = send(daemon.post("/sessions").json(&request)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Samples arrive every 20 ms, but none read after the registration can list a process that
    // is not on the machine, so the session is not judged gone yet.
    let carol_listed = || async {
        let sessions: SessionsResponse = daemon.get("/sessions").await.json().await.unwrap();
        sessions
            .sessions
            .iter()
            .any(|s| s.holder.session.0 == "carol")
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(carol_listed().await, "carol was forgotten at once");

    // A sample read after it did, and still lacking the process, ends the session.
    eventually("carol to be forgotten", || async { !carol_listed().await }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn test_acquire_on_idle_machine_is_granted_at_once() {
    let daemon = Daemon::start().await;
    let acquired = daemon.acquire_build(alice(), 0).await;
    assert_eq!(acquired.lease.state, LeaseState::Active);
    assert!(acquired.verdict.fits, "{:?}", acquired.verdict);
    assert_eq!(acquired.lease.class, Some(JobClass::CpuHeavy));

    let active = daemon.leases("?state=active").await;
    assert_eq!(
        active.iter().map(|lease| lease.id).collect::<Vec<_>>(),
        [acquired.lease.id]
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_second_build_queues_and_starts_after_release() {
    let daemon = Daemon::start().await;
    let first = daemon.acquire_build(alice(), 0).await.lease;
    let second = daemon.acquire_build(bob(), 0).await;
    assert_eq!(second.lease.state, LeaseState::Queued);
    assert!(!second.verdict.fits);
    assert!(
        second
            .verdict
            .reasons
            .iter()
            .any(|reason| reason.starts_with("cores:")),
        "{:?}",
        second.verdict
    );

    let released: ReleaseResponse = daemon
        .release(first.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(released.lease.state, LeaseState::Released);
    assert_eq!(
        daemon.heartbeat_state(second.lease.id, "bob").await,
        LeaseState::Active
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_forgotten_lease_ends_once_its_session_idles_and_the_queue_moves_on() {
    let mut config = Config::default();
    config.leases.idle_release_secs = 1;
    let daemon = Daemon::start_with(config, |_| {}).await;
    let set_alice_cores = |cores| {
        daemon.machine.lock().unwrap().processes[0].usage.cores = cores;
    };
    // Like lease 254: the build ran, the session went quiet, and nobody released the lease.
    set_alice_cores(6.0);
    let first = daemon.acquire_build(alice(), 0).await.lease;
    let second = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(second.state, LeaseState::Queued);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(
        daemon.heartbeat_state(first.id, "alice").await,
        LeaseState::Active
    );

    set_alice_cores(0.02);
    eventually("bob's build to start", || async {
        daemon.heartbeat_state(second.id, "bob").await == LeaseState::Active
    })
    .await;
    let ended = daemon
        .leases("?session=alice")
        .await
        .into_iter()
        .find(|lease| lease.id == first.id)
        .unwrap();
    assert_eq!(
        (ended.state, ended.end_cause),
        (LeaseState::Expired, Some(EndCause::Expired))
    );

    let path = "/history/runs?fingerprint=cargo%20build%7C&limit=5";
    let client = &daemon;
    let run_of = |id: LeaseId| async move {
        let response: HistoryRunsResponse = client.get(path).await.json().await.unwrap();
        response
            .runs
            .into_iter()
            .find(|run| run.lease_id == Some(id))
    };
    eventually("the run in history", || async {
        run_of(first.id).await.is_some()
    })
    .await;
    let run = run_of(first.id).await.unwrap();
    assert_eq!(run.end_cause, Some(EndCause::Expired));
    // The run ends when the session went idle, not when the daemon ended the lease.
    let ended_at_ms = ended.ended_at_ms.unwrap();
    assert!(run.ended_at_ms <= ended_at_ms - 1_000, "{run:?} {ended:?}");
    assert_eq!(run.busy.map(|busy| busy.cores), Some(6.0), "{run:?}");

    // Bob was not waiting when his lease started and never used it, so it ends too, and his
    // next wait says the command still has to run.
    eventually("bob's unused lease to end", || async {
        daemon.heartbeat_state(second.id, "bob").await == LeaseState::Expired
    })
    .await;
    let response = daemon.wait(second.id, "bob", 0).await;
    assert_eq!(response.status(), StatusCode::OK);
    let answer: AcquireResponse = response.json().await.unwrap();
    assert_eq!(answer.lease.end_cause, Some(EndCause::Expired));
    let reasons = answer.verdict.reasons.join(" | ");
    assert!(reasons.contains("after it started"), "{reasons}");
    daemon.stop().await;
}

/// Like leases 2421 to 2441: `bash script.sh` leaves its session's tree and reads 0 cores
/// there, yet its lease lasts while the script's root runs.
#[tokio::test]
async fn test_lease_bound_to_an_idle_looking_script_lasts_while_its_root_runs() {
    let mut config = Config::default();
    config.leases.idle_release_secs = 1;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // Reported 20 s ago, so only the running root can keep the lease.
    let script = BoundProcess {
        pid: 7_100,
        start_time: now_secs - 20,
    };
    let mut stored = None;
    let daemon = Daemon::start_with(config, |conn| {
        let id = stored_active_lease(conn, alice(), 1);
        let binding = LeaseBinding {
            tool_use_id: "toolu_script".into(),
            bound_at_ms: i64::try_from(script.start_time * 1_000).unwrap(),
            root: Some(script),
            guard: false,
            ended: false,
        };
        repo::set_bindings(conn, id, &[binding]).unwrap();
        stored = Some(id);
    })
    .await;
    let id = stored.unwrap();
    daemon.add_process(RawProcess {
        parent_pid: Some(ALICE_PID),
        name: "bash.exe".into(),
        ..process(script.pid, script.start_time)
    });

    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(
        daemon.heartbeat_state(id, "alice").await,
        LeaseState::Active
    );

    daemon
        .machine
        .lock()
        .unwrap()
        .processes
        .retain(|process| process.pid != script.pid);
    eventually("the lease to end after its script", || async {
        daemon.heartbeat_state(id, "alice").await == LeaseState::Expired
    })
    .await;
    daemon.stop().await;
}

/// A long run under an 8-core lease that settles at 2 cores is lowered after a full window,
/// its session is told, and a build queued behind it starts at once.
#[tokio::test]
async fn test_settled_long_run_is_lowered_and_the_queued_build_starts() {
    let mut config = Config::default();
    config.resize.delay_secs = 0;
    config.resize.interval_secs = 10;
    config.resize.window_secs = 10;
    let now_ms = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let root = BoundProcess {
        pid: 7_200,
        start_time: u64::try_from(now_ms / 1_000 - 5).unwrap(),
    };
    let mut stored = None;
    let daemon = Daemon::start_with(config, |conn| {
        let draft = LeaseDraft {
            holder: alice(),
            kind: LeaseKind::Normal,
            class: None,
            profile: JobProfile {
                cores: 8.0,
                ram_mb: 100,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 3_600,
            },
            min_cores: 2.0,
            min_ram_mb: None,
            declared_cores: None,
            label: "long run".into(),
            cwd: String::new(),
            requested_at_ms: now_ms,
            expires_at_ms: now_ms + 1,
            resize_hold: None,
            automatic: None,
        };
        let lease = repo::insert_lease(conn, &draft).unwrap();
        repo::transition_lease(conn, lease.id, LeaseState::Active, now_ms, "granted").unwrap();
        let binding = LeaseBinding {
            tool_use_id: "toolu_long".into(),
            bound_at_ms: now_ms - 5_000,
            root: Some(root),
            guard: false,
            ended: false,
        };
        repo::set_bindings(conn, lease.id, &[binding]).unwrap();
        stored = Some(lease.id);
    })
    .await;
    let id = stored.unwrap();
    // The holder runs in its strict job on Windows, so the measurement has no gap there.
    let alice_job = Some((ALICE_PID, 100));
    daemon.machine.lock().unwrap().processes[0].job = alice_job;
    daemon.add_process(RawProcess {
        parent_pid: Some(ALICE_PID),
        name: "python.exe".into(),
        usage: ResourceUsage {
            cores: 2.0,
            ..ResourceUsage::default()
        },
        job: alice_job,
        ..process(root.pid, root.start_time)
    });
    let queued = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(queued.state, LeaseState::Queued);

    let deadline = Instant::now() + Duration::from_secs(20);
    while daemon.heartbeat_state(queued.id, "bob").await != LeaseState::Active {
        assert!(Instant::now() < deadline, "the queued build never started");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let lease = daemon
        .leases("?session=alice")
        .await
        .into_iter()
        .find(|lease| lease.id == id)
        .unwrap();
    assert_eq!(lease.state, LeaseState::Active);
    // 2 cores plus the 25% margin, rounded up to half a core.
    assert_eq!(lease.profile.cores, 2.5);
    assert_eq!(lease.min_cores, Some(2.0));
    let [resize] = lease.resizes.as_slice() else {
        panic!("expected one resize: {:?}", lease.resizes);
    };
    assert_eq!((resize.from_cores, resize.to_cores), (8.0, 2.5));
    assert_eq!(
        resize.cause,
        allot_shared::types::ResizeCause::MeasuredBelow
    );
    // The window's first 10 s averages may still be ramping up to the 2 cores.
    assert!(
        resize
            .measured_cores
            .is_some_and(|cores| (cores - 2.0).abs() < 0.1),
        "{resize:?}"
    );

    let notices = daemon.session_notices("alice").await;
    let [notice] = notices.as_slice() else {
        panic!("expected one notice: {notices:?}");
    };
    assert_eq!(notice.kind, NoticeKind::Resized);
    assert_eq!(notice.lease.as_ref().map(|lease| lease.lease_id), Some(id));
    assert_eq!(notice.resize.as_ref(), Some(resize));
    let ui = daemon.ui_state().await;
    assert!(
        ui.session_notices
            .iter()
            .any(|shown| shown.id == notice.id && shown.kind == NoticeKind::Resized),
        "{:?}",
        ui.session_notices
    );
    daemon.stop().await;
}

/// A run under an 8-core, 8 GB lease shrunk to 3 cores and 2 GB that keeps 5 cores and 4,000 MB
/// busy grows back in both after a full window, into the free room and in one resize, and its
/// session is told once.
#[tokio::test]
async fn test_shrunk_lease_that_runs_over_grows_back_into_free_room() {
    let mut config = Config::default();
    config.resize.delay_secs = 0;
    config.resize.interval_secs = 10;
    config.resize.window_secs = 10;
    let now_ms = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let root = BoundProcess {
        pid: 7_300,
        start_time: u64::try_from(now_ms / 1_000 - 5).unwrap(),
    };
    let mut stored = None;
    let daemon = Daemon::start_with(config, |conn| {
        let draft = LeaseDraft {
            holder: alice(),
            kind: LeaseKind::Normal,
            class: None,
            profile: JobProfile {
                cores: 8.0,
                ram_mb: 8_192,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 3_600,
            },
            min_cores: 2.0,
            min_ram_mb: Some(1_024),
            declared_cores: None,
            label: "long run".into(),
            cwd: String::new(),
            requested_at_ms: now_ms,
            expires_at_ms: now_ms + 1,
            resize_hold: None,
            automatic: None,
        };
        let lease = repo::insert_lease(conn, &draft).unwrap();
        repo::transition_lease(conn, lease.id, LeaseState::Active, now_ms, "granted").unwrap();
        let granted = JobProfile {
            cores: 3.0,
            ram_mb: 2_048,
            ..lease.profile
        };
        repo::shrink_lease(conn, lease.id, &granted).unwrap();
        let binding = LeaseBinding {
            tool_use_id: "toolu_long".into(),
            bound_at_ms: now_ms - 5_000,
            root: Some(root),
            guard: false,
            ended: false,
        };
        repo::set_bindings(conn, lease.id, &[binding]).unwrap();
        stored = Some(lease.id);
    })
    .await;
    let id = stored.unwrap();
    // The holder runs in its strict job on Windows, so the measurement has no gap there.
    let alice_job = Some((ALICE_PID, 100));
    daemon.machine.lock().unwrap().processes[0].job = alice_job;
    daemon.add_process(RawProcess {
        parent_pid: Some(ALICE_PID),
        name: "python.exe".into(),
        usage: ResourceUsage {
            cores: 5.0,
            ram_mb: 4_000,
            ..ResourceUsage::default()
        },
        job: alice_job,
        ..process(root.pid, root.start_time)
    });

    let lease_of = || async {
        daemon
            .leases("?session=alice")
            .await
            .into_iter()
            .find(|lease| lease.id == id)
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let lease = loop {
        let lease = lease_of().await;
        if !lease.resizes.is_empty() {
            break lease;
        }
        assert!(Instant::now() < deadline, "the lease never grew: {lease:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(lease.state, LeaseState::Active);
    // 5 cores plus the 25% margin, rounded up to half a core.
    assert_eq!(lease.profile.cores, 6.5);
    assert_eq!(lease.asked_cores, Some(8.0));
    // 4,000 MB plus the 25% margin, rounded up to 256.
    assert_eq!(lease.profile.ram_mb, 5_120);
    assert_eq!(lease.asked_ram_mb, Some(8_192));
    let [resize] = lease.resizes.as_slice() else {
        panic!("expected one resize: {:?}", lease.resizes);
    };
    assert_eq!((resize.from_cores, resize.to_cores), (3.0, 6.5));
    assert_eq!(
        (resize.from_ram_mb, resize.to_ram_mb, resize.measured_ram_mb),
        (Some(2_048), Some(5_120), Some(4_000))
    );
    assert_eq!(
        resize.cause,
        allot_shared::types::ResizeCause::MeasuredAbove
    );
    // The window's first 10 s averages may still be ramping up to the 5 cores.
    assert!(
        resize
            .measured_cores
            .is_some_and(|cores| (cores - 5.0).abs() < 0.1),
        "{resize:?}"
    );

    let notices = daemon.session_notices("alice").await;
    let [notice] = notices.as_slice() else {
        panic!("expected one notice: {notices:?}");
    };
    assert_eq!(notice.kind, NoticeKind::Resized);
    assert_eq!(notice.resize.as_ref(), Some(resize));
    daemon.stop().await;
}

#[tokio::test]
async fn test_acquire_wait_returns_as_soon_as_the_lease_starts() {
    let daemon = Arc::new(Daemon::start().await);
    let first = daemon.acquire_build(alice(), 0).await.lease;

    let waiter = daemon.clone();
    let started = Instant::now();
    let second = tokio::spawn(async move { waiter.acquire_build(bob(), 30).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!second.is_finished());
    daemon.release(first.id, "alice").await;

    let second = second.await.unwrap();
    assert_eq!(second.lease.state, LeaseState::Active);
    assert!(started.elapsed() < Duration::from_secs(5));
    Arc::into_inner(daemon).unwrap().stop().await;
}

#[tokio::test]
async fn test_acquire_wait_longer_than_the_ttl_keeps_the_queued_lease_alive() {
    let mut config = Config::default();
    config.leases.heartbeat_ttl_secs = 1;
    let daemon = Arc::new(Daemon::start_with(config, |_| {}).await);
    let first = daemon.acquire_build(alice(), 0).await.lease;

    let keeper = daemon.clone();
    let heartbeats = tokio::spawn(async move {
        loop {
            keeper.heartbeat(first.id, "alice").await;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
    let second = daemon.acquire_build(bob(), 3).await;
    heartbeats.abort();
    let _ = heartbeats.await;

    assert_eq!(
        second.lease.state,
        LeaseState::Queued,
        "{:?}",
        second.verdict
    );
    assert_eq!(
        daemon.heartbeat_state(second.lease.id, "bob").await,
        LeaseState::Queued
    );
    Arc::into_inner(daemon).unwrap().stop().await;
}

#[tokio::test]
async fn test_lease_of_a_dead_holder_expires() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(lease.state, LeaseState::Active);

    daemon
        .machine
        .lock()
        .unwrap()
        .processes
        .retain(|process| process.pid != BOB_PID);
    eventually("the lease to expire", || async {
        daemon.heartbeat_state(lease.id, "bob").await == LeaseState::Expired
    })
    .await;
    let expired = daemon.leases("?state=expired").await;
    assert_eq!(expired[0].id, lease.id);
    daemon.stop().await;
}

#[tokio::test]
async fn test_lease_of_a_holder_the_last_sample_does_not_list_yet_is_not_expired() {
    // A script that starts its holder and asks for a lease at once meets a sample that was read
    // before the holder existed. The holder is alive, since it just made the request.
    let daemon = Daemon::start().await;
    let carol = holder("carol", CAROL_PID, 300);

    let lease = daemon.acquire_build(carol, 0).await.lease;
    assert_ne!(lease.state, LeaseState::Expired, "{lease:?}");

    // The samples from here on list it, and hold the lease whatever came before.
    daemon
        .machine
        .lock()
        .unwrap()
        .processes
        .push(process(CAROL_PID, 300));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(
        daemon.heartbeat_state(lease.id, "carol").await,
        LeaseState::Active
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_lease_of_a_holder_the_samples_never_list_expires() {
    // The same start, but the process is gone: a sample read after the request lacks it.
    let daemon = Daemon::start().await;
    let carol = holder("carol", CAROL_PID, 300);

    let lease = daemon.acquire_build(carol, 0).await.lease;
    eventually("the lease to expire", || async {
        daemon.heartbeat_state(lease.id, "carol").await == LeaseState::Expired
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn test_heartbeat_and_release_check_the_owner() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;

    assert_eq!(
        daemon.heartbeat(lease.id, "bob").await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        daemon.release(lease.id, "bob").await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        daemon.heartbeat(LeaseId(999), "alice").await.status(),
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        daemon.release(lease.id, "alice").await.status(),
        StatusCode::OK
    );
    let again: ReleaseResponse = daemon
        .release(lease.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(again.lease.state, LeaseState::Released);
    daemon.stop().await;
}

#[tokio::test]
async fn test_invalid_profile_is_unprocessable() {
    let daemon = Daemon::start().await;
    let profile = ProfileSpec::Custom(JobProfile {
        cores: 1.0,
        ram_mb: 100,
        gpu_pct: 150.0,
        vram_mb: 0,
        est_secs: 10,
    });
    let response = daemon.acquire(alice(), profile, 0).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(response.text().await.unwrap().contains("gpu_pct"));
    daemon.stop().await;
}

#[tokio::test]
async fn test_preset_resolves_to_its_profile_and_unknown_ones_are_listed() {
    let daemon = Daemon::start().await;
    let preset = |name: &str| ProfileSpec::Preset(name.into());
    let response = daemon.acquire(alice(), preset("cpu_small"), 0).await;
    assert_eq!(response.status(), StatusCode::OK);
    let acquired: AcquireResponse = response.json().await.unwrap();
    assert_eq!(acquired.lease.class, None);
    let sizing = *Config::default().presets.get("cpu_small").unwrap();
    assert_eq!(acquired.lease.profile, sizing.profile);
    assert_eq!(acquired.lease.min_cores, Some(sizing.minimum()));

    let response = daemon.acquire(bob(), preset("huge"), 0).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let text = response.text().await.unwrap();
    assert!(
        text.contains("unknown preset `huge`") && text.contains("cpu_small"),
        "{text}"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_lease_records_asked_cores_and_resolves_its_minimum() {
    let daemon = Daemon::start().await;
    let custom = ProfileSpec::Custom(JobProfile {
        cores: 3.0,
        ram_mb: 100,
        gpu_pct: 0.0,
        vram_mb: 0,
        est_secs: 30,
    });
    let heavy = ProfileSpec::Class(JobClass::CpuHeavy);
    // 13.6 usable cores: the first build takes 8, the second starts on the 5.6 left, and the
    // custom job, whose default minimum is half its cores, waits with its full request.
    let cases = [
        (alice(), heavy.clone(), Some(2.5), 8.0, 2.5, 8.0),
        (bob(), heavy, None, 8.0, 4.0, 5.6),
        (alice(), custom, None, 3.0, 1.5, 3.0),
    ];
    for (holder, profile, min_cores, asked, min, granted) in cases {
        let request = AcquireRequest {
            holder,
            profile,
            kind: LeaseKind::Normal,
            min_cores,
            min_ram_mb: None,
            label: "cargo build".into(),
            cwd: None,
            wait_timeout_secs: 0,
            automatic: None,
        };
        let response = send(daemon.post("/leases").json(&request)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let lease = response.json::<AcquireResponse>().await.unwrap().lease;
        assert_eq!(lease.asked_cores, Some(asked), "{lease:?}");
        assert_eq!(lease.min_cores, Some(min), "{lease:?}");
        assert!((lease.profile.cores - granted).abs() < 1e-4, "{lease:?}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn test_shrunk_grant_is_stored_and_explained() {
    let daemon = Daemon::start().await;
    daemon.acquire_build(alice(), 0).await;
    let profile = ProfileSpec::Class(JobClass::CpuHeavy);
    let response = daemon.acquire(bob(), profile, 0).await;
    let shrunk: AcquireResponse = response.json().await.unwrap();
    assert_eq!(
        shrunk.lease.state,
        LeaseState::Active,
        "{:?}",
        shrunk.verdict
    );
    assert_eq!(shrunk.verdict.reasons, ["granted 5.6 of 8.0 cores"]);
    assert_eq!(shrunk.lease.asked_cores, Some(8.0));

    let stored = daemon.leases("").await;
    let stored = stored
        .iter()
        .find(|lease| lease.id == shrunk.lease.id)
        .unwrap();
    assert!((stored.profile.cores - 5.6).abs() < 1e-4, "{stored:?}");
    assert_eq!(stored.asked_cores, Some(8.0));
    daemon.stop().await;
}

#[tokio::test]
async fn test_benchmark_minimum_is_its_full_request() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_benchmark(alice(), 0).await.lease;
    assert_eq!(lease.min_cores, lease.asked_cores);
    assert_eq!(lease.min_cores, Some(lease.profile.cores));
    daemon.stop().await;
}

#[tokio::test]
async fn test_min_cores_out_of_range_is_rejected_by_acquire_and_can_fit() {
    let daemon = Daemon::start().await;
    for min_cores in [0.0, -1.0, 8.5] {
        let request = AcquireRequest {
            holder: alice(),
            profile: ProfileSpec::Class(JobClass::CpuHeavy),
            kind: LeaseKind::Normal,
            min_cores: Some(min_cores),
            min_ram_mb: None,
            label: "cargo build".into(),
            cwd: None,
            wait_timeout_secs: 0,
            automatic: None,
        };
        let response = send(daemon.post("/leases").json(&request)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(response.text().await.unwrap().contains("min_cores"));

        let request = CanFitRequest {
            profile: ProfileSpec::Class(JobClass::CpuHeavy),
            kind: LeaseKind::Normal,
            min_cores: Some(min_cores),
            min_ram_mb: None,
            label: None,
            cwd: None,
        };
        let response = send(daemon.post("/can-fit").json(&request)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(response.text().await.unwrap().contains("min_cores"));
    }
    daemon.stop().await;
}

#[tokio::test]
async fn test_min_ram_is_recorded_stored_and_refused_out_of_range() {
    let daemon = Daemon::start().await;
    let acquire = |min_ram_mb| AcquireRequest {
        holder: alice(),
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb,
        label: "cargo build".into(),
        cwd: None,
        wait_timeout_secs: 0,
        automatic: None,
    };
    let response = send(daemon.post("/leases").json(&acquire(Some(1_024)))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let lease = response.json::<AcquireResponse>().await.unwrap().lease;
    // An idle machine has all the class's RAM free, so nothing shrinks.
    assert_eq!(
        (lease.profile.ram_mb, lease.min_ram_mb),
        (4_096, Some(1_024))
    );
    let stored = daemon.leases("").await;
    assert_eq!(stored[0].min_ram_mb, Some(1_024));

    for min_ram_mb in [0, 4_097] {
        let response = send(daemon.post("/leases").json(&acquire(Some(min_ram_mb)))).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(response.text().await.unwrap().contains("min_ram_mb"));

        let request = CanFitRequest {
            profile: ProfileSpec::Class(JobClass::CpuHeavy),
            kind: LeaseKind::Normal,
            min_cores: None,
            min_ram_mb: Some(min_ram_mb),
            label: None,
            cwd: None,
        };
        let response = send(daemon.post("/can-fit").json(&request)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(response.text().await.unwrap().contains("min_ram_mb"));
    }
    daemon.stop().await;
}

#[tokio::test]
async fn test_ram_shrunk_grant_is_stored_explained_and_kept_out_of_history() {
    let daemon = Daemon::start().await;
    // 27,852 MB usable less 4,000 in use and 21,700 reserved leave 2,152.
    let big = ProfileSpec::Custom(JobProfile {
        cores: 1.0,
        ram_mb: 21_700,
        gpu_pct: 0.0,
        vram_mb: 0,
        est_secs: 30,
    });
    let big = daemon.acquire(alice(), big, 0).await;
    let big: AcquireResponse = big.json().await.unwrap();
    assert_eq!(big.lease.state, LeaseState::Active, "{:?}", big.verdict);

    let can_fit = CanFitRequest {
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: Some(1_024),
        label: None,
        cwd: None,
    };
    let response = send(daemon.post("/can-fit").json(&can_fit)).await;
    let verdict: Verdict = response.json().await.unwrap();
    assert!(verdict.fits);
    assert_eq!(verdict.reasons, ["would be granted 2.0 of 4.0 GB RAM"]);

    let request = AcquireRequest {
        holder: bob(),
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: Some(1_024),
        label: "cargo test".into(),
        cwd: None,
        wait_timeout_secs: 0,
        automatic: None,
    };
    let response = send(daemon.post("/leases").json(&request)).await;
    let shrunk: AcquireResponse = response.json().await.unwrap();
    assert_eq!(shrunk.verdict.reasons, ["granted 2.0 of 4.0 GB RAM"]);
    let ram = |lease: &Lease| (lease.profile.ram_mb, lease.asked_ram_mb, lease.min_ram_mb);
    let expected = (2_048, Some(4_096), Some(1_024));
    let id = shrunk.lease.id;
    assert_eq!(ram(&shrunk.lease), expected);
    assert_eq!(shrunk.lease.profile.cores, 8.0);
    let stored = daemon.leases("").await;
    let stored = stored.iter().find(|lease| lease.id == id).unwrap();
    assert_eq!(ram(stored), expected);
    let state = daemon.ui_state().await;
    let shown = state.active.iter().find(|job| job.lease.id == id).unwrap();
    assert_eq!(ram(&shown.lease), expected);

    let granted_at = shrunk.lease.granted_at_ms.unwrap();
    daemon.wait_for_samples_after(granted_at, 2).await;
    let released = daemon.release_response(id, "bob").await;
    assert!(!released.run.expect("what the run used").counted);
    let path = "/history/runs?fingerprint=cargo%20test%7C&limit=5";
    let runs: HistoryRunsResponse = daemon.get(path).await.json().await.unwrap();
    assert!(runs.runs[0].ram_shrunk);
    assert_eq!(runs.stats, None);
    daemon.stop().await;
}

#[tokio::test]
async fn test_low_impact_job_runs_beside_an_active_benchmark() {
    let daemon = Daemon::start_with(quick_benchmark_config(5), |_| {}).await;
    let benchmark = daemon.acquire_benchmark(alice(), 5).await.lease;
    assert_eq!(benchmark.state, LeaseState::Active);

    let low = daemon
        .acquire(bob(), ProfileSpec::Preset("low_impact".into()), 0)
        .await;
    let low: AcquireResponse = low.json().await.unwrap();
    assert_eq!(low.lease.state, LeaseState::Active, "{:?}", low.verdict);
    let small = daemon
        .acquire(bob(), ProfileSpec::Preset("cpu_small".into()), 0)
        .await;
    let small: AcquireResponse = small.json().await.unwrap();
    assert_eq!(small.lease.state, LeaseState::Queued);
    daemon.stop().await;
}

#[tokio::test]
async fn test_can_fit_reports_the_shortfall_or_the_cores_it_would_grant() {
    let daemon = Daemon::start().await;
    let request = |min_cores| CanFitRequest {
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores,
        min_ram_mb: None,
        label: None,
        cwd: None,
    };
    let can_fit = |min_cores| send(daemon.post("/can-fit").json(&request(min_cores)));
    let verdict: Verdict = can_fit(Some(8.0)).await.json().await.unwrap();
    assert!(verdict.fits);
    assert!(verdict.reasons.is_empty(), "{verdict:?}");

    daemon.acquire_build(alice(), 0).await;
    let verdict: Verdict = can_fit(Some(8.0)).await.json().await.unwrap();
    assert!(!verdict.fits);
    assert!(verdict.wait_estimate_secs.is_some());
    // The class's own minimum, 4 cores, fits in the 5.6 left.
    let verdict: Verdict = can_fit(None).await.json().await.unwrap();
    assert!(verdict.fits);
    assert_eq!(verdict.reasons, ["would be granted 5.6 of 8.0 cores"]);
    daemon.stop().await;
}

/// Stores an active one-core lease of `holder` that a previous run granted at `at_ms`.
fn stored_active_lease(conn: &mut SqliteConnection, holder: Holder, at_ms: i64) -> LeaseId {
    let draft = LeaseDraft {
        holder,
        kind: LeaseKind::Normal,
        class: None,
        profile: JobProfile {
            cores: 1.0,
            ram_mb: 100,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 300,
        },
        min_cores: 1.0,
        min_ram_mb: None,
        declared_cores: None,
        label: "old build".into(),
        cwd: String::new(),
        requested_at_ms: at_ms,
        expires_at_ms: at_ms + 1,
        resize_hold: None,
        automatic: None,
    };
    let lease = repo::insert_lease(conn, &draft).unwrap();
    repo::transition_lease(conn, lease.id, LeaseState::Active, at_ms, "granted").unwrap();
    lease.id
}

#[tokio::test]
async fn test_leases_left_from_a_previous_run_are_restored_and_dead_holders_expire() {
    let mut ids = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        let live = stored_active_lease(conn, alice(), 1);
        let dead = stored_active_lease(conn, holder("ghost", 9_999, 1), 1);
        ids = Some((live, dead));
    })
    .await;
    let (live, dead) = ids.unwrap();

    // The stored deadline passed long ago; the restore gave the live holder a fresh one.
    assert_eq!(
        daemon.heartbeat_state(live, "alice").await,
        LeaseState::Active
    );
    let leases = daemon.leases("").await;
    assert_eq!(leases[1].id, dead);
    assert_eq!(leases[1].state, LeaseState::Expired);
    let mut conn = daemon.db();
    let reasons: Vec<String> = [live, dead]
        .map(|id| {
            repo::lease_events(&mut conn, id)
                .unwrap()
                .pop()
                .unwrap()
                .reason
        })
        .into();
    assert_eq!(
        reasons,
        ["restored after a daemon restart", "holder process exited"]
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_restart_keeps_active_and_queued_leases_in_their_order() {
    let daemon = Daemon::start().await;
    let first = daemon.acquire_build(alice(), 0).await.lease;
    let second = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(second.state, LeaseState::Queued);

    let daemon = daemon.restart().await;
    let states: Vec<(LeaseId, LeaseState)> = daemon
        .leases("")
        .await
        .iter()
        .map(|lease| (lease.id, lease.state))
        .collect();
    assert_eq!(
        states,
        [
            (first.id, LeaseState::Active),
            (second.id, LeaseState::Queued)
        ]
    );
    // The queued lease still waits for the restored active one, then starts when it ends.
    let waiting = daemon.wait(second.id, "bob", 0).await;
    let waiting: AcquireResponse = waiting.json().await.unwrap();
    assert_eq!(waiting.lease.state, LeaseState::Queued);
    let released = daemon.release_response(first.id, "alice").await;
    assert_eq!(released.lease.state, LeaseState::Released);
    // The request was acquired before the restart, so this daemon does not know it.
    assert_eq!(released.next, None);
    assert_eq!(
        daemon.heartbeat_state(second.id, "bob").await,
        LeaseState::Active
    );
    // The run spanned the restart, so it left no history.
    let history: HistoryResponse = daemon.get("/history").await.json().await.unwrap();
    assert!(history.jobs.is_empty(), "{history:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn test_startup_prunes_leases_past_their_retention() {
    let day_ms = 86_400_000;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let mut ids = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        let old = stored_active_lease(conn, alice(), now - 40 * day_ms);
        repo::transition_lease(conn, old, LeaseState::Released, now - 40 * day_ms, "done").unwrap();
        let recent = stored_active_lease(conn, alice(), now - day_ms);
        repo::transition_lease(conn, recent, LeaseState::Released, now - day_ms, "done").unwrap();
        ids = Some((old, recent));
    })
    .await;
    let (old, recent) = ids.unwrap();

    eventually("the old lease to be pruned", || async {
        daemon.leases("").await.iter().all(|lease| lease.id != old)
    })
    .await;
    assert_eq!(daemon.leases("").await[0].id, recent);
    daemon.stop().await;
}

#[tokio::test]
async fn test_config_change_takes_effect_and_a_rejected_one_is_reported() {
    let daemon = Daemon::start().await;
    // Lowering stays off: polling leaves idle runs behind, and three that were sampled would lower
    // the build to history's floor, whatever size the class has.
    let write_config = |cores: u32, rest: &str| {
        daemon.write_config(&format!(
            "[estimates]\nlower = false\n[classes.cpu_heavy]\ncores = {cores}\n{rest}"
        ));
    };
    // A build of whatever size the class has now, down to its own minimum.
    let acquire = || async {
        let profile = ProfileSpec::Class(JobClass::CpuHeavy);
        let response = daemon.acquire(alice(), profile, 0).await;
        response.json::<AcquireResponse>().await.unwrap()
    };
    write_config(2, "");
    eventually("the new class profile", || async {
        let acquired = acquire().await.lease;
        daemon.release(acquired.id, "alice").await;
        acquired.profile.cores == 2.0
    })
    .await;

    write_config(2, "[leases]\nheartbeat_ttl_secs = 0\n");
    eventually("the rejection in /health", || async {
        daemon
            .health()
            .await
            .config_error
            .is_some_and(|error| error.contains("leases.heartbeat_ttl_secs"))
    })
    .await;
    // `/health` needs no token, so it names the file but not the folder it is in.
    let folder = daemon.dir.path().display().to_string();
    let error = daemon.health().await.config_error.unwrap();
    assert!(error.starts_with("config.toml"), "{error}");
    assert!(!error.contains(&folder), "{error}");
    let kept = acquire().await.lease;
    assert_eq!(kept.profile.cores, 2.0);
    daemon.release(kept.id, "alice").await;

    write_config(3, "");
    eventually("the fixed config", || async {
        daemon.health().await.config_error.is_none()
    })
    .await;
    assert_eq!(acquire().await.lease.profile.cores, 3.0);
    daemon.stop().await;
}

#[tokio::test]
async fn test_wait_resumes_a_queued_lease_and_checks_the_owner() {
    let daemon = Arc::new(Daemon::start().await);
    let first = daemon.acquire_build(alice(), 0).await.lease;
    let second = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(second.state, LeaseState::Queued);

    assert_eq!(
        daemon.wait(second.id, "alice", 0).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        daemon.wait(LeaseId(999), "bob", 0).await.status(),
        StatusCode::NOT_FOUND
    );

    let waiter = daemon.clone();
    let resumed = tokio::spawn(async move {
        let response = waiter.wait(second.id, "bob", 30).await;
        response.json::<AcquireResponse>().await.unwrap()
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!resumed.is_finished());
    daemon.release(first.id, "alice").await;

    let resumed = resumed.await.unwrap();
    assert_eq!(resumed.lease.id, second.id);
    assert_eq!(resumed.lease.state, LeaseState::Active);
    Arc::into_inner(daemon).unwrap().stop().await;
}

fn quick_benchmark_config(max_quiet_wait_secs: u64) -> Config {
    let mut config = Config::default();
    config.benchmark.quiet_secs = 1;
    config.benchmark.max_quiet_wait_secs = max_quiet_wait_secs;
    config
}

#[tokio::test]
async fn test_benchmark_on_a_quiet_machine_reports_and_stores_its_noise() {
    let daemon = Daemon::start_with(quick_benchmark_config(5), |_| {}).await;
    let lease = daemon.acquire_benchmark(alice(), 5).await.lease;
    assert_eq!(lease.state, LeaseState::Active);
    // About ten samples while the benchmark runs.
    tokio::time::sleep(Duration::from_millis(200)).await;

    let released = daemon.release_response(lease.id, "alice").await;
    let noise = released.noise.expect("a noise report");
    assert!(noise.quiet_at_start);
    assert_eq!((noise.avg_cpu_pct, noise.peak_cpu_pct), (0.0, 0.0));

    let pool = open_pool(&daemon.dir.path().join("allot.db")).unwrap();
    let mut conn = pool.get().unwrap();
    let runs = repo::recent_job_runs(&mut conn, "cargo bench|", 10).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].lease_id, Some(lease.id));
    assert_eq!(runs[0].noise, Some(noise));
    let events = repo::lease_events(&mut conn, lease.id).unwrap();
    assert!(
        events[1].reason.starts_with("granted after 1s of quiet"),
        "{events:?}"
    );

    let again = daemon.release_response(lease.id, "alice").await;
    assert_eq!(again.noise, None);
    daemon.stop().await;
}

#[tokio::test]
async fn test_benchmark_on_a_busy_machine_is_granted_without_quiet() {
    let daemon = Arc::new(Daemon::start_with(quick_benchmark_config(2), |_| {}).await);
    daemon.machine.lock().unwrap().cpu_total_pct = 50.0;

    let queued = daemon.acquire_benchmark(alice(), 0).await;
    assert_eq!(queued.lease.state, LeaseState::Queued);
    assert!(
        matches!(
            queued.verdict.benchmark,
            Some(BenchmarkProgress::Measuring { .. } | BenchmarkProgress::Noisy { .. })
        ),
        "{:?}",
        queued.verdict
    );

    let response = daemon.wait(queued.lease.id, "alice", 10).await;
    let resumed: AcquireResponse = response.json().await.unwrap();
    assert_eq!(resumed.lease.state, LeaseState::Active);
    let granted_at = resumed
        .lease
        .granted_at_ms
        .expect("an active lease has a grant time");
    daemon.wait_for_samples_after(granted_at, 2).await;

    let released = daemon.release_response(queued.lease.id, "alice").await;
    assert!(!released.noise.expect("a noise report").quiet_at_start);
    let pool = open_pool(&daemon.dir.path().join("allot.db")).unwrap();
    let events = repo::lease_events(&mut pool.get().unwrap(), queued.lease.id).unwrap();
    assert!(
        events[1]
            .reason
            .starts_with("granted without quiet after 2s"),
        "{events:?}"
    );
    Arc::into_inner(daemon).unwrap().stop().await;
}

#[tokio::test]
async fn test_released_run_raises_the_next_estimate_and_shows_in_history() {
    let daemon = Daemon::start().await;
    let set_alice_usage = |cores, ram_mb| {
        let mut machine = daemon.machine.lock().unwrap();
        machine.processes[0].usage = ResourceUsage {
            cores,
            ram_mb,
            ..ResourceUsage::default()
        };
    };
    // Set before the grant, so every sample of the run sees the load.
    set_alice_usage(12.0, 6_000);
    let first = daemon.acquire_build(alice(), 0).await;
    assert_eq!(first.lease.profile.cores, 8.0);
    assert!(first.verdict.reasons.is_empty(), "{:?}", first.verdict);
    // About ten samples while the build runs.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let released = daemon.release_response(first.lease.id, "alice").await;
    // Only after the release, or a sample of the run may see the reset.
    set_alice_usage(0.0, 0);
    assert_eq!(released.noise, None);
    let run = released.run.expect("what the run used");
    assert!(run.counted);
    assert_eq!((run.used.cores, run.used.ram_mb), (12.0, 6_000));
    let next = released.next.expect("what the next run reserves");
    assert_eq!((next.profile.cores, next.profile.ram_mb), (12.0, 6_000));
    assert_eq!(
        next.reasons,
        [
            "cores 12.0 from p90 of 1 past run(s) (declared 8.0)",
            "RAM 6000 MB from p90 of 1 past run(s) (declared 4096 MB)",
        ]
    );

    let history: HistoryResponse = daemon.get("/history").await.json().await.unwrap();
    assert_eq!(history.jobs.len(), 1);
    let job = &history.jobs[0];
    assert_eq!((job.fingerprint.as_str(), job.runs), ("cargo build|", 1));
    assert_eq!(job.learned.map(|profile| profile.ram_mb), Some(6_000));
    let stats = job.stats.expect("statistics of the run");
    assert_eq!((stats.runs, Some(stats.p90)), (1, job.learned));
    assert_eq!((stats.median, stats.max), (run.used, run.used));

    let path = "/history/runs?fingerprint=cargo%20build%7C&limit=5";
    let runs: HistoryRunsResponse = daemon.get(path).await.json().await.unwrap();
    assert_eq!(runs.runs.len(), 1);
    assert_eq!(runs.runs[0].lease_id, Some(first.lease.id));
    assert!(!runs.runs[0].overlapped && !runs.runs[0].ram_shrunk);
    assert_eq!(runs.stats, Some(stats));

    // A differently written command line of the same job finds the run.
    let request = CanFitRequest {
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: None,
        label: Some("cd app && cargo build 2>&1".into()),
        cwd: None,
    };
    let verdict: Verdict = send(daemon.post("/can-fit").json(&request))
        .await
        .json()
        .await
        .unwrap();
    assert!(verdict.fits, "{verdict:?}");
    assert_eq!(
        verdict.reasons,
        [
            "cores 12.0 from p90 of 1 past run(s) (declared 8.0)",
            "RAM 6000 MB from p90 of 1 past run(s) (declared 4096 MB)",
        ]
    );

    let second = daemon.acquire_build(bob(), 0).await;
    assert_eq!(second.lease.profile.cores, 12.0);
    assert_eq!(second.lease.profile.ram_mb, 6_000);
    assert_eq!(second.verdict.reasons.len(), 2, "{:?}", second.verdict);
    daemon.stop().await;
}

#[tokio::test]
async fn test_short_burst_in_a_long_lease_raises_the_next_estimate_to_the_burst() {
    let daemon = Daemon::start().await;
    let set_alice_cores = |cores| {
        daemon.machine.lock().unwrap().processes[0].usage.cores = cores;
    };
    let now_ms = || {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        i64::try_from(elapsed.as_millis()).unwrap()
    };
    // Like lease 35: idle around a short build, so the whole-lease average stays low. Each
    // phase waits for samples, not for time: a loaded runner may sample too late for a fixed
    // sleep. The fake sampler stamps a sample after reading the load, so the second one
    // stamped after a change is the first sure to carry it.
    set_alice_cores(0.03);
    let first = daemon.acquire_build(alice(), 0).await;
    let granted_at = first
        .lease
        .granted_at_ms
        .expect("an idle machine grants at once");
    daemon.wait_for_samples_after(granted_at, 4).await;
    set_alice_cores(12.0);
    let burst_at = now_ms();
    daemon.wait_for_samples_after(burst_at, 2).await;
    set_alice_cores(0.03);
    let idle_at = now_ms();
    // At most one burst sample per 20 ms interval, plus the queued ones; twice as many idle
    // samples keep the average below the burst however long the burst wait took.
    let burst_samples = usize::try_from((idle_at - burst_at) / 20 + 6).unwrap();
    daemon
        .wait_for_samples_after(idle_at, 2 * burst_samples)
        .await;
    daemon.release_response(first.lease.id, "alice").await;

    let path = "/history/runs?fingerprint=cargo%20build%7C&limit=5";
    let runs: HistoryRunsResponse = daemon.get(path).await.json().await.unwrap();
    let run = &runs.runs[0];
    assert!(run.avg.cores < 8.0, "{run:?}");
    assert_eq!(run.busy.map(|busy| busy.cores), Some(12.0), "{run:?}");

    let second = daemon.acquire_build(bob(), 0).await;
    assert_eq!(second.lease.profile.cores, 12.0);
    assert_eq!(
        second.verdict.reasons,
        ["cores 12.0 from p90 of 1 past run(s) (declared 8.0)"]
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_three_light_runs_lower_the_next_estimate_and_its_minimum() {
    let daemon = Daemon::start().await;
    {
        let mut machine = daemon.machine.lock().unwrap();
        machine.processes[0].usage = ResourceUsage {
            cores: 2.0,
            ram_mb: 1_000,
            ..ResourceUsage::default()
        };
    }
    let mut last = None;
    for _ in 0..3 {
        let run = daemon.acquire_build(alice(), 0).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        last = Some(daemon.release_response(run.lease.id, "alice").await);
    }
    daemon.machine.lock().unwrap().processes[0].usage = ResourceUsage::default();
    let last = last.unwrap();
    let used = last.run.expect("what the last run used").used;
    assert_eq!((used.cores, used.ram_mb), (2.0, 1_000));
    // The third run makes lowering start, so the release already says the next run lowers.
    let next = last.next.expect("what the next run reserves");
    assert!(
        next.reasons.contains(
            &"RAM 1100 MB from the highest peak of 3 past run(s) plus 10% (declared 4096 MB)"
                .to_owned()
        ),
        "{next:?}"
    );

    // Without a minimum of its own, the class default (4) does not hold the lowering back,
    // and the minimum it may shrink to follows the lowered cores.
    let response = daemon
        .acquire(bob(), ProfileSpec::Class(JobClass::CpuHeavy), 0)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let lowered: AcquireResponse = response.json().await.unwrap();
    assert!(
        (lowered.lease.profile.cores - 2.2).abs() < 1e-4,
        "{lowered:?}"
    );
    assert_eq!(lowered.lease.profile.ram_mb, 1_100);
    assert_eq!(lowered.lease.min_cores, Some(lowered.lease.profile.cores));
    assert_eq!(lowered.lease.asked_cores, Some(lowered.lease.profile.cores));
    assert_eq!(lowered.lease.declared_cores, Some(8.0));
    assert_eq!(
        lowered.verdict.reasons[..2],
        [
            "cores 2.2 from p90 of 3 past run(s) plus 10% (declared 8.0)",
            "RAM 1100 MB from the highest peak of 3 past run(s) plus 10% (declared 4096 MB)",
        ]
    );
    daemon.release_response(lowered.lease.id, "bob").await;

    // A minimum the request names bounds the lowering: 8 of 8 cores stay.
    let named = daemon.acquire_build(bob(), 0).await;
    assert_eq!(named.lease.profile.cores, 8.0);
    assert_eq!(named.lease.profile.ram_mb, 1_100);
    assert_eq!(named.lease.declared_cores, None);
    // The same request as alice's runs reserves what her last release predicted.
    assert_eq!(named.lease.profile, next.profile);
    daemon.stop().await;
}

/// Holds an active lease for alice and starts bob's acquire, which waits up to 60 s behind it.
async fn open_acquire_wait(daemon: &Daemon) -> JoinHandle<Response> {
    daemon.acquire_build(alice(), 0).await;
    let waiting = tokio::spawn(send(daemon.build_request(bob(), 60)));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished());
    waiting
}

/// The answer to an acquire wait cut short by a shutdown: still queued, with a resume hint.
async fn assert_answered_for_restart(waiting: JoinHandle<Response>) {
    let response = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let answer: AcquireResponse = response.json().await.unwrap();
    assert_eq!(answer.lease.state, LeaseState::Queued);
    let reasons = answer.verdict.reasons.join(" | ");
    assert!(reasons.contains("allotd is restarting"), "{reasons}");
}

#[tokio::test]
async fn test_shutdown_route_answers_open_acquire_waits_at_once() {
    let mut daemon = Daemon::start().await;
    let waiting = open_acquire_wait(&daemon).await;
    let started = Instant::now();

    let response = send(daemon.post("/shutdown")).await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let server = daemon.server.take().unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(5), server).await;
    stopped.unwrap().unwrap().unwrap();

    assert!(started.elapsed() < Duration::from_secs(5));
    assert_answered_for_restart(waiting).await;
}

#[tokio::test]
async fn test_external_shutdown_answers_open_acquire_waits_at_once() {
    let daemon = Daemon::start().await;
    let waiting = open_acquire_wait(&daemon).await;
    let started = Instant::now();

    tokio::time::timeout(Duration::from_secs(5), daemon.stop())
        .await
        .unwrap();

    assert!(started.elapsed() < Duration::from_secs(5));
    assert_answered_for_restart(waiting).await;
}

#[tokio::test]
async fn test_shutdown_route_stops_the_server() {
    let mut daemon = Daemon::start().await;
    let anonymous = daemon
        .client
        .post(daemon.url("/shutdown"))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let response = send(daemon.post("/shutdown")).await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let server = daemon.server.take().unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(5), server).await;
    stopped.unwrap().unwrap().unwrap();
}

/// Makes the test binary, run as `sleep_helper`, sleep instead of returning at once.
const HELPER_VAR: &str = "ALLOT_DAEMON_TEST_HELPER";

/// How long a helper lives when nobody kills it, so a failed test leaves nothing behind.
const HELPER_LIFETIME: Duration = Duration::from_secs(60);

#[test]
#[ignore = "helper process for the kill test; does nothing without ALLOT_DAEMON_TEST_HELPER"]
fn sleep_helper() {
    if env::var_os(HELPER_VAR).is_some() {
        thread::sleep(HELPER_LIFETIME);
    }
}

/// A sleeping copy of this test binary, the only kind of process these tests kill. Dropping it
/// terminates it if it still runs.
struct Helper {
    child: Child,
    start_time: u64,
}

impl Helper {
    fn spawn() -> Self {
        let child = Command::new(env::current_exe().unwrap())
            .args(["sleep_helper", "--exact", "--ignored"])
            .env(HELPER_VAR, "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let start_time = allot_sampler::process_table()
            .get(child.id())
            .expect("the helper is running")
            .start_time;
        Self { child, start_time }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The helper as a fake-sampler process started by `parent_pid`.
    fn as_child_of(&self, parent_pid: u32) -> RawProcess {
        RawProcess {
            parent_pid: Some(parent_pid),
            name: helper_name(),
            ..process(self.pid(), self.start_time)
        }
    }

    /// Waits up to 5 s for the helper to exit and returns how it ended.
    fn exit_status(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("helper {} is still running", self.pid());
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn helper_name() -> String {
    env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

impl Daemon {
    async fn bind(&self, id: LeaseId, session: &str, tool_use_id: &str) -> Response {
        let path = format!("/leases/{}/bind?session={session}", id.0);
        let request = BindRequest {
            tool_use_id: tool_use_id.into(),
            command: Some("cargo build".into()),
        };
        send(self.post(&path).json(&request)).await
    }

    async fn kill(&self, id: LeaseId) -> Response {
        send(self.post(&format!("/leases/{}/kill", id.0))).await
    }

    async fn guard(&self, id: LeaseId, request: &GuardRequest) -> Response {
        send(self.post(&format!("/leases/{}/guard", id.0)).json(request)).await
    }

    async fn remove(&self, id: LeaseId) -> Response {
        send(self.post(&format!("/leases/{}/remove", id.0))).await
    }

    async fn notices(&self, session: &str) -> Vec<Notice> {
        let response = self.get(&format!("/notices?session={session}")).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json::<NoticesResponse>().await.unwrap().notices
    }

    async fn deliver(&self, id: LeaseId, session: &str) -> Response {
        send(self.post(&format!("/notices/{}/delivered?session={session}", id.0))).await
    }

    async fn session_notices(&self, session: &str) -> Vec<SessionNotice> {
        let response = self
            .get(&format!("/session-notices?session={session}"))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        response
            .json::<SessionNoticesResponse>()
            .await
            .unwrap()
            .notices
    }

    async fn deliver_session_notice(&self, id: NoticeId, session: &str) -> Response {
        send(self.post(&format!(
            "/session-notices/{}/delivered?session={session}",
            id.0
        )))
        .await
    }

    async fn ui_state(&self) -> UiState {
        let response = self.get("/ui/state").await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    fn add_process(&self, process: RawProcess) {
        self.machine.lock().unwrap().processes.push(process);
    }
}

#[tokio::test]
async fn test_calls_ended_is_accepted_for_any_tool_call() {
    let daemon = Daemon::start().await;
    let request = CallEndedRequest {
        session: SessionKey("alice".into()),
        tool_use_id: "toolu_01Done".into(),
        background_task_id: None,
    };
    let response = send(daemon.post("/calls/ended").json(&request)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn test_kill_terminates_only_the_bound_tree_and_leaves_a_notice() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    let bound = daemon.bind(lease.id, "alice", "toolu_01Kill").await;
    assert_eq!(bound.status(), StatusCode::NO_CONTENT);

    let mut command = Helper::spawn();
    daemon.add_process(command.as_child_of(ALICE_PID));
    eventually("the command's process to be bound", || async {
        let state = daemon.ui_state().await;
        state.active[0]
            .process
            .as_ref()
            .is_some_and(|process| process.bound && process.pid == command.pid())
    })
    .await;
    // Started after the binding, so it is another command of the same session.
    let mut other = Helper::spawn();
    daemon.add_process(other.as_child_of(ALICE_PID));
    tokio::time::sleep(Duration::from_millis(100)).await;

    let response = daemon.kill(lease.id).await;
    assert_eq!(response.status(), StatusCode::OK);
    let killed: KillResponse = response.json().await.unwrap();
    let terminated: Vec<u32> = killed
        .terminated
        .iter()
        .map(|process| process.pid)
        .collect();
    assert_eq!(terminated, [command.pid()]);
    assert!(killed.failed.is_empty(), "{killed:?}");
    assert_eq!(killed.untouched_reason, None);
    assert_eq!(killed.lease.state, LeaseState::Expired);
    assert_eq!(killed.lease.end_cause, Some(EndCause::Killed));

    let status = command.exit_status();
    #[cfg(windows)]
    assert_eq!(status.code(), Some(-1));
    #[cfg(unix)]
    assert_eq!(status.signal(), Some(15));
    assert!(other.child.try_wait().unwrap().is_none());
    let notices = daemon.notices("alice").await;
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (notices[0].lease_id, notices[0].cause),
        (lease.id, EndCause::Killed)
    );
    assert!(daemon.leases("?state=active").await.is_empty());
    let recent = daemon.ui_state().await.recent;
    assert_eq!(recent[0].lease_id, Some(lease.id));
    assert_eq!(recent[0].end_cause, Some(EndCause::Killed));
    daemon.stop().await;
}

#[tokio::test]
async fn test_kill_of_an_automatic_lease_ends_its_command_unless_that_is_a_guess() {
    const BOBS_COMMAND_PID: u32 = 5_009_001;
    let daemon = Daemon::start().await;
    let acquire = |holder: Holder, tool_use_id: &'static str| {
        let request = small_request(holder, Some(AutomaticCall::new(tool_use_id)));
        let request = daemon.post("/leases").json(&request);
        async move {
            let response = send(request).await.json::<AcquireResponse>().await;
            response.unwrap().lease.id
        }
    };
    let root_of = |id: LeaseId| {
        let daemon = &daemon;
        async move {
            let leases = daemon.leases("?state=active").await;
            let lease = leases.into_iter().find(|lease| lease.id == id).unwrap();
            lease.bindings[0].root.map(|root| root.pid)
        }
    };
    // Both calls are let through before the process starts, so either could have started it,
    // however slowly this test runs: start times are whole seconds.
    let first = acquire(alice(), "toolu_a").await;
    let second = acquire(alice(), "toolu_b").await;
    let other = acquire(bob(), "toolu_c").await;
    let mut command = Helper::spawn();
    let shell = Some(CommandShell::Fresh);
    daemon.add_process(RawProcess {
        shell,
        ..command.as_child_of(ALICE_PID)
    });
    // A sample that shows bob's command, added last, shows alice's too.
    let bobs = RawProcess {
        parent_pid: Some(BOB_PID),
        shell,
        ..process(BOBS_COMMAND_PID, command.start_time)
    };
    daemon.add_process(bobs);
    eventually("a sample with both commands", || async {
        root_of(other).await == Some(BOBS_COMMAND_PID)
    })
    .await;
    assert_eq!(root_of(first).await, None);
    assert_eq!(root_of(second).await, None);
    let response = daemon.kill(second).await;
    assert_eq!(response.status(), StatusCode::OK);
    let killed: KillResponse = response.json().await.unwrap();
    assert!(killed.terminated.is_empty(), "{killed:?}");
    assert!(killed.untouched_reason.is_some());
    assert_eq!(killed.lease.end_cause, Some(EndCause::Killed));
    assert!(command.child.try_wait().unwrap().is_none());

    eventually("the process to be the first call's", || async {
        root_of(first).await == Some(command.pid())
    })
    .await;
    let killed: KillResponse = daemon.kill(first).await.json().await.unwrap();
    let terminated: Vec<u32> = killed
        .terminated
        .iter()
        .map(|process| process.pid)
        .collect();
    assert_eq!(terminated, [command.pid()]);
    command.exit_status();
    daemon.stop().await;
}

#[tokio::test]
async fn test_kill_terminates_the_tree_of_every_call_bound_to_the_lease() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    let root_of = |tool_use_id: &'static str| {
        let daemon = &daemon;
        async move {
            daemon
                .leases("?state=active")
                .await
                .first()
                .and_then(|lease| {
                    lease
                        .bindings
                        .iter()
                        .find(|binding| binding.tool_use_id == tool_use_id)?
                        .root
                })
                .map(|root| root.pid)
        }
    };
    let bound = daemon.bind(lease.id, "alice", "toolu_script").await;
    assert_eq!(bound.status(), StatusCode::NO_CONTENT);
    let script = Helper::spawn();
    daemon.add_process(script.as_child_of(ALICE_PID));
    eventually("the script's root", || async {
        root_of("toolu_script").await == Some(script.pid())
    })
    .await;
    // A later call of the session while the script runs binds its own root beside it.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let later = daemon.bind(lease.id, "alice", "toolu_tail").await;
    assert_eq!(later.status(), StatusCode::NO_CONTENT);
    let tail = Helper::spawn();
    daemon.add_process(tail.as_child_of(ALICE_PID));
    eventually("the later call's root", || async {
        root_of("toolu_tail").await == Some(tail.pid())
    })
    .await;
    assert_eq!(root_of("toolu_script").await, Some(script.pid()));

    let response = daemon.kill(lease.id).await;
    assert_eq!(response.status(), StatusCode::OK);
    let killed: KillResponse = response.json().await.unwrap();
    let mut terminated: Vec<u32> = killed
        .terminated
        .iter()
        .map(|process| process.pid)
        .collect();
    terminated.sort_unstable();
    let mut expected = vec![script.pid(), tail.pid()];
    expected.sort_unstable();
    assert_eq!(terminated, expected);
    assert_eq!(killed.untouched_reason, None);
    let notices = daemon.notices("alice").await;
    assert_eq!(notices[0].tool_use_id.as_deref(), Some("toolu_tail"));
    daemon.stop().await;
}

#[tokio::test]
async fn test_kill_also_ends_what_the_command_moved_out_of_its_tree() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    let bound = daemon.bind(lease.id, "alice", "toolu_script").await;
    assert_eq!(bound.status(), StatusCode::NO_CONTENT);
    let mut command = Helper::spawn();
    daemon.add_process(command.as_child_of(ALICE_PID));
    // The script's tree: its parent exited, but it runs in alice's strict job.
    let mut cut = Helper::spawn();
    let holder = alice();
    daemon.add_process(RawProcess {
        job: Some((holder.pid, holder.pid_start_time)),
        ..cut.as_child_of(999_999)
    });
    eventually("the command's process to be bound", || async {
        let state = daemon.ui_state().await;
        state.active[0]
            .process
            .as_ref()
            .is_some_and(|process| process.bound && process.pid == command.pid())
    })
    .await;
    let alice_usage = || async {
        let snapshot: Snapshot = daemon.get("/snapshot").await.json().await.unwrap();
        snapshot
            .sessions
            .into_iter()
            .find(|session| session.holder == holder)
            .unwrap()
    };
    // The cut tree counts in the session.
    eventually("the cut process in alice's session", || async {
        alice_usage()
            .await
            .processes
            .iter()
            .any(|process| process.pid == cut.pid())
    })
    .await;
    let alice_usage = alice_usage().await;
    // The fake holder runs in no job, so a Windows allotd cannot see what leaves its tree.
    let causes: Vec<GapCause> = alice_usage.gaps.iter().map(|gap| gap.cause).collect();
    let expected = if cfg!(windows) {
        vec![GapCause::NoHolderJob]
    } else {
        Vec::new()
    };
    assert_eq!(causes, expected);
    let shown = daemon.ui_state().await;
    let alice = shown
        .sessions
        .iter()
        .find(|session| session.session.0 == "alice")
        .unwrap();
    let shown_causes: Vec<GapCause> = alice.gaps.iter().map(|gap| gap.cause).collect();
    assert_eq!(shown_causes, expected, "the panels see the same gaps");

    let response = daemon.kill(lease.id).await;
    assert_eq!(response.status(), StatusCode::OK);
    let killed: KillResponse = response.json().await.unwrap();
    let mut terminated: Vec<u32> = killed
        .terminated
        .iter()
        .map(|process| process.pid)
        .collect();
    terminated.sort_unstable();
    let mut expected = vec![command.pid(), cut.pid()];
    expected.sort_unstable();
    assert_eq!(terminated, expected);
    for helper in [&mut command, &mut cut] {
        let status = helper.exit_status();
        #[cfg(windows)]
        assert_eq!(status.code(), Some(-1));
        #[cfg(unix)]
        assert_eq!(status.signal(), Some(15));
    }
    daemon.stop().await;
}

/// A guard request for `process` that names `session` and `holder_pid`.
fn guard_request(
    process: BoundProcess,
    session: Option<&str>,
    holder_pid: Option<u32>,
) -> GuardRequest {
    GuardRequest {
        process,
        session: session.map(|session| SessionKey(session.into())),
        holder_pid,
        command: Some("make".into()),
    }
}

/// `allot guard` as PID `pid`, in a script tree whose parent exited.
fn guard_process(pid: u32, start_time: u64) -> RawProcess {
    RawProcess {
        parent_pid: Some(999_999),
        name: CLI_EXE.into(),
        ..process(pid, start_time)
    }
}

#[tokio::test]
async fn test_guard_binds_its_process_only_to_an_active_lease_of_its_session() {
    let daemon = Daemon::start().await;
    let active = daemon.acquire_build(alice(), 0).await.lease;
    let queued = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(queued.state, LeaseState::Queued);
    let first = BoundProcess {
        pid: 31_000,
        start_time: 1_000,
    };
    let second = BoundProcess {
        pid: 31_001,
        start_time: 1_000,
    };
    for guard in [first, second] {
        daemon.add_process(guard_process(guard.pid, guard.start_time));
    }
    let refused = [
        (active.id, guard_request(first, Some("bob"), None)),
        (active.id, guard_request(first, None, Some(BOB_PID))),
        (
            active.id,
            guard_request(first, Some("alice"), Some(BOB_PID)),
        ),
    ];
    for (id, request) in refused {
        let response = daemon.guard(id, &request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{request:?}");
    }
    let nobody = guard_request(first, None, None);
    let response = daemon.guard(active.id, &nobody).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let bobs = guard_request(first, Some("bob"), Some(BOB_PID));
    let response = daemon.guard(queued.id, &bobs).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let alices = guard_request(first, Some("alice"), None);
    let response = daemon.guard(LeaseId(404), &alices).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = daemon
        .guard(
            active.id,
            &guard_request(first, Some("alice"), Some(ALICE_PID)),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = daemon
        .guard(active.id, &guard_request(second, None, Some(ALICE_PID)))
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let bindings = daemon.leases("?state=active").await[0].bindings.clone();
    let roots: Vec<(Option<BoundProcess>, bool)> = bindings
        .iter()
        .map(|binding| (binding.root, binding.guard))
        .collect();
    assert_eq!(roots, [(Some(first), true), (Some(second), true)]);

    let released = daemon
        .delete(&format!("/leases/{}?session=alice", active.id.0))
        .await;
    assert_eq!(released.status(), StatusCode::OK);
    let response = daemon.guard(active.id, &alices).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    daemon.stop().await;
}

#[tokio::test]
async fn test_kill_ends_the_guarded_command_and_spares_the_guard() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    let mut guard = Helper::spawn();
    daemon.add_process(RawProcess {
        name: CLI_EXE.into(),
        ..guard.as_child_of(999_999)
    });
    let root = BoundProcess {
        pid: guard.pid(),
        start_time: guard.start_time,
    };
    let request = guard_request(root, Some("alice"), Some(ALICE_PID));
    assert_eq!(
        daemon.guard(lease.id, &request).await.status(),
        StatusCode::NO_CONTENT
    );
    let mut command = Helper::spawn();
    daemon.add_process(command.as_child_of(guard.pid()));
    // The guarded tree counts in alice's session although it no longer reaches her holder.
    eventually("the guarded command in alice's session", || async {
        let snapshot: Snapshot = daemon.get("/snapshot").await.json().await.unwrap();
        snapshot.sessions.iter().any(|session| {
            session.holder == alice()
                && session
                    .processes
                    .iter()
                    .any(|process| process.pid == command.pid())
        })
    })
    .await;

    let response = daemon.kill(lease.id).await;
    assert_eq!(response.status(), StatusCode::OK);
    let killed: KillResponse = response.json().await.unwrap();
    let terminated: Vec<u32> = killed
        .terminated
        .iter()
        .map(|process| process.pid)
        .collect();
    assert_eq!(terminated, [command.pid()]);
    let status = command.exit_status();
    #[cfg(windows)]
    assert_eq!(status.code(), Some(-1));
    #[cfg(unix)]
    assert_eq!(status.signal(), Some(15));
    assert!(guard.child.try_wait().unwrap().is_none());
    daemon.stop().await;
}

#[tokio::test]
async fn test_kill_without_a_bound_tree_ends_the_lease_and_terminates_nothing() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;

    let killed: KillResponse = daemon.kill(lease.id).await.json().await.unwrap();
    assert!(killed.terminated.is_empty());
    assert_eq!(
        killed.untouched_reason.as_deref(),
        Some("the lease has no bound process tree")
    );
    assert_eq!(killed.lease.end_cause, Some(EndCause::Killed));
    assert_eq!(daemon.kill(lease.id).await.status(), StatusCode::CONFLICT);
    assert_eq!(
        daemon.kill(LeaseId(404)).await.status(),
        StatusCode::NOT_FOUND
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_remove_answers_the_acquire_waiting_on_the_lease() {
    let daemon = Daemon::start().await;
    let waiting = open_acquire_wait(&daemon).await;
    let queued = daemon.leases("?state=queued").await;
    let id = queued[0].id;
    let active = daemon.leases("?state=active").await[0].id;
    assert_eq!(daemon.remove(active).await.status(), StatusCode::CONFLICT);
    assert_eq!(daemon.kill(id).await.status(), StatusCode::CONFLICT);

    let started = Instant::now();
    let response = daemon.remove(id).await;
    assert_eq!(response.status(), StatusCode::OK);
    let removed: RemoveResponse = response.json().await.unwrap();
    assert_eq!(removed.lease.end_cause, Some(EndCause::Removed));

    let answer = tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    let answer: AcquireResponse = answer.json().await.unwrap();
    assert_eq!(answer.lease.id, id);
    assert_eq!(answer.lease.state, LeaseState::Expired);
    assert_eq!(answer.lease.end_cause, Some(EndCause::Removed));
    assert!(!answer.verdict.fits);
    let reasons = answer.verdict.reasons.join(" | ");
    assert!(
        reasons.contains("removed this request from the queue"),
        "{reasons}"
    );

    let resumed: AcquireResponse = daemon.wait(id, "bob", 30).await.json().await.unwrap();
    assert_eq!(resumed.lease.end_cause, Some(EndCause::Removed));
    assert_eq!(daemon.remove(id).await.status(), StatusCode::CONFLICT);
    assert_eq!(daemon.notices("bob").await[0].cause, EndCause::Removed);
    daemon.stop().await;
}

#[tokio::test]
async fn test_notice_is_delivered_once_and_only_to_its_session() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    assert_eq!(daemon.kill(lease.id).await.status(), StatusCode::OK);
    assert!(daemon.notices("bob").await.is_empty());
    assert_eq!(
        daemon.deliver(lease.id, "bob").await.status(),
        StatusCode::FORBIDDEN
    );

    let first: DeliveredResponse = daemon
        .deliver(lease.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert!(first.delivered);
    let again: DeliveredResponse = daemon
        .deliver(lease.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert!(!again.delivered);
    assert!(daemon.notices("alice").await.is_empty());
    let shown = daemon.ui_state().await.notices;
    assert_eq!(shown[0].lease_id, lease.id);
    assert!(shown[0].delivered_at_ms.is_some());
    assert_eq!(
        daemon.deliver(LeaseId(404), "alice").await.status(),
        StatusCode::NOT_FOUND
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_session_notices_carry_a_kill_by_id_and_share_its_delivery() {
    let daemon = Daemon::start().await;
    let lease = daemon.acquire_build(alice(), 0).await.lease;
    assert_eq!(daemon.kill(lease.id).await.status(), StatusCode::OK);
    assert!(daemon.session_notices("bob").await.is_empty());
    let pending = daemon.session_notices("alice").await;
    assert_eq!(pending.len(), 1);
    let notice = &pending[0];
    assert_eq!(notice.kind, NoticeKind::Killed);
    assert_eq!(notice.lease.as_ref().unwrap().lease_id, lease.id);
    assert_eq!(
        daemon
            .deliver_session_notice(notice.id, "bob")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );

    let first: DeliveredResponse = daemon
        .deliver_session_notice(notice.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert!(first.delivered);
    assert!(daemon.notices("alice").await.is_empty());
    assert!(daemon.session_notices("alice").await.is_empty());
    let again: DeliveredResponse = daemon
        .deliver(lease.id, "alice")
        .await
        .json()
        .await
        .unwrap();
    assert!(!again.delivered);
    let shown = daemon.ui_state().await.session_notices;
    assert_eq!(shown[0].id, notice.id);
    assert!(shown[0].delivered_at_ms.is_some());
    assert_eq!(
        daemon
            .deliver_session_notice(NoticeId(404), "alice")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_busy_session_with_no_lease_is_told_once_and_a_leased_one_never() {
    let mut config = Config::default();
    config.leases.unleased_secs = 1;
    let daemon = Daemon::start_with(config, |_| {}).await;
    let set_cores = |index: usize, cores| {
        daemon.machine.lock().unwrap().processes[index].usage.cores = cores;
    };
    // Bob builds under a lease; Alice runs a script the hook did not recognise.
    let bobs = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(bobs.state, LeaseState::Active);
    let request = RegisterSessionRequest { holder: alice() };
    let response = send(daemon.post("/sessions").json(&request)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    set_cores(0, 6.0);
    set_cores(1, 6.0);

    eventually("alice's unleased-load notice", || async {
        !daemon.session_notices("alice").await.is_empty()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let pending = daemon.session_notices("alice").await;
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].kind, NoticeKind::UnleasedLoad);
    let load = pending[0].load.as_ref().unwrap();
    assert!(load.cores >= 2.0, "{load:?}");
    assert!(
        pending[0].at_ms - load.since_ms >= 1_000,
        "{:?}",
        pending[0]
    );
    assert!(daemon.session_notices("bob").await.is_empty());
    assert!(daemon.notices("alice").await.is_empty());
    let shown = daemon.ui_state().await;
    assert_eq!(shown.session_notices.len(), 1);
    assert!(shown.notices.is_empty());
    let told = |state: &UiState, key: &str| {
        state
            .sessions
            .iter()
            .find(|session| session.session.0 == key)
            .and_then(|session| session.unleased.as_ref())
            .map(|notice| notice.id)
    };
    assert_eq!(told(&shown, "alice"), Some(pending[0].id));
    assert_eq!(told(&shown, "bob"), None);

    // Quiet for the hold time ends the episode, so the panels stop showing it.
    set_cores(0, 0.0);
    set_cores(1, 0.0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while told(&daemon.ui_state().await, "alice").is_some() {
        assert!(Instant::now() < deadline, "alice's episode never ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.stop().await;
}

#[tokio::test]
async fn test_bind_checks_the_owner_and_the_state() {
    let daemon = Daemon::start().await;
    let active = daemon.acquire_build(alice(), 0).await.lease;
    let queued = daemon.acquire_build(bob(), 0).await.lease;

    let cases = [
        (active.id, "bob", "toolu_1", StatusCode::FORBIDDEN),
        (active.id, "alice", " ", StatusCode::UNPROCESSABLE_ENTITY),
        (queued.id, "bob", "toolu_2", StatusCode::CONFLICT),
        (LeaseId(404), "alice", "toolu_3", StatusCode::NOT_FOUND),
        (active.id, "alice", "toolu_4", StatusCode::NO_CONTENT),
    ];
    for (id, session, tool_use_id, status) in cases {
        let response = daemon.bind(id, session, tool_use_id).await;
        assert_eq!(response.status(), status, "{session} {tool_use_id}");
    }
    let later = daemon.bind(active.id, "alice", "toolu_6").await;
    assert_eq!(later.status(), StatusCode::NO_CONTENT);
    let stored = repo::get_lease(&mut daemon.db(), active.id)
        .unwrap()
        .unwrap();
    let reported: Vec<(&str, Option<BoundProcess>)> = stored
        .bindings
        .iter()
        .map(|binding| (binding.tool_use_id.as_str(), binding.root))
        .collect();
    assert_eq!(reported, [("toolu_4", None), ("toolu_6", None)]);

    daemon.release_response(active.id, "alice").await;
    let ended = daemon.bind(active.id, "alice", "toolu_5").await;
    assert_eq!(ended.status(), StatusCode::CONFLICT);
    daemon.stop().await;
}

/// Fails when `live` has a key `golden` lacks or the other way round, or a value of another
/// JSON type. A `null` on either side matches anything, and arrays compare their first items.
fn assert_same_shape(path: &str, live: &Value, golden: &Value) {
    match (live, golden) {
        (Value::Null, _) | (_, Value::Null) => {}
        (Value::Object(live), Value::Object(golden)) => {
            let live_keys: Vec<&String> = live.keys().collect();
            let golden_keys: Vec<&String> = golden.keys().collect();
            assert_eq!(live_keys, golden_keys, "keys of {path}");
            for (key, value) in live {
                assert_same_shape(&format!("{path}.{key}"), value, &golden[key]);
            }
        }
        (Value::Array(live), Value::Array(golden)) => {
            if let (Some(live), Some(golden)) = (live.first(), golden.first()) {
                assert_same_shape(&format!("{path}[0]"), live, golden);
            }
        }
        (Value::Number(_), Value::Number(_))
        | (Value::String(_), Value::String(_))
        | (Value::Bool(_), Value::Bool(_)) => {}
        _ => panic!("{path} is {live} here but {golden} in the fixture"),
    }
}

#[tokio::test]
async fn test_ui_state_has_the_shape_of_the_busy_fixture() {
    let daemon = Daemon::start().await;
    daemon.add_process(RawProcess {
        parent_pid: Some(ALICE_PID),
        name: "cargo.exe".into(),
        exe: Some(r"C:\Users\Mehran\.cargo\bin\cargo.exe".into()),
        usage: ResourceUsage {
            cores: 6.0,
            ram_mb: 900,
            gpu_pct: 0.0,
            vram_mb: 0,
        },
        ..process(7_001, 300)
    });
    let request = AcquireRequest {
        holder: alice(),
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: Some(2_048),
        label: "cargo build --release".into(),
        cwd: Some(r"E:\work\app".into()),
        wait_timeout_secs: 0,
        automatic: None,
    };
    let response = send(daemon.post("/leases").json(&request)).await;
    assert_eq!(response.status(), StatusCode::OK);
    daemon.acquire_build(bob(), 0).await;
    let removed = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(daemon.remove(removed.id).await.status(), StatusCode::OK);
    eventually("the session's busiest process", || async {
        daemon.ui_state().await.active[0].process.is_some()
    })
    .await;

    let state = daemon.ui_state().await;
    assert_eq!(state.service.pid, process::id());
    assert!(state.first_session_at_ms.is_some());
    assert_eq!(state.active.len(), 1);
    let shown = state.active[0].process.as_ref().unwrap();
    assert_eq!((shown.pid, shown.bound), (7_001, false));
    assert_eq!(state.queue[0].position, 1);
    assert!(!state.queue[0].verdict.fits);
    assert_eq!(state.meters.cpu.reserved_cores, 8.0);
    assert!(!state.meters.cpu.history_pct.is_empty());
    assert!(state.meters.cpu.history_pct.len() <= 24);
    let alice_session = state
        .sessions
        .iter()
        .find(|session| session.session.0 == "alice")
        .unwrap();
    assert_eq!(alice_session.cwd.as_deref(), Some(r"E:\work\app"));
    assert_eq!(state.notices[0].cause, EndCause::Removed);

    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../contract/fixtures/ui-state-busy.json");
    let golden: Value = serde_json::from_str(&fs::read_to_string(fixture).unwrap()).unwrap();
    let live: Value = daemon.get("/ui/state").await.json().await.unwrap();
    assert_same_shape("ui_state", &live, &golden);
    daemon.stop().await;
}

#[tokio::test]
async fn test_ui_state_waits_for_the_first_sample_and_needs_the_token() {
    let daemon = Daemon::start().await;
    let anonymous = daemon
        .client
        .get(daemon.url("/ui/state"))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    let state = daemon.ui_state().await;
    assert_eq!(state.first_session_at_ms, None);
    assert!(state.active.is_empty() && state.queue.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn test_graceful_shutdown_after_the_flyout_routes_answers_open_acquire_waits() {
    let daemon = Daemon::start().await;
    let waiting = open_acquire_wait(&daemon).await;
    daemon.ui_state().await;
    let queued = daemon.acquire_build(alice(), 0).await.lease;
    assert_eq!(daemon.remove(queued.id).await.status(), StatusCode::OK);
    daemon.notices("alice").await;

    // Well under the 60 s the open wait asks for. No tighter: stopping also closes the database
    // and deletes the test's folder, which a loaded machine can stretch past a second.
    tokio::time::timeout(Duration::from_secs(5), daemon.stop())
        .await
        .unwrap();

    assert_answered_for_restart(waiting).await;
}

/// Answers to a resize, as a session or as the user.
impl Daemon {
    async fn answer(&self, id: LeaseId, session: Option<&str>, body: Value) -> Response {
        let path = match session {
            Some(session) => format!("/leases/{}/answer?session={session}", id.0),
            None => format!("/leases/{}/answer", id.0),
        };
        send(self.post(&path).json(&body)).await
    }

    async fn answered(&self, id: LeaseId, session: Option<&str>, body: Value) -> AnswerResponse {
        let response = self.answer(id, session, body).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }
}

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// An active 8-core lease of alice's, `long run` with a 2-core minimum, that allotd lowered
/// to 3 cores.
fn lowered_long_run(conn: &mut SqliteConnection) -> LeaseId {
    let now_ms = now_ms();
    let draft = LeaseDraft {
        holder: alice(),
        kind: LeaseKind::Normal,
        class: None,
        profile: JobProfile {
            cores: 8.0,
            ram_mb: 100,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 3_600,
        },
        min_cores: 2.0,
        min_ram_mb: None,
        declared_cores: None,
        label: "long run".into(),
        cwd: String::new(),
        requested_at_ms: now_ms,
        expires_at_ms: now_ms + 1,
        resize_hold: None,
        automatic: None,
    };
    let lease = repo::insert_lease(conn, &draft).unwrap();
    repo::transition_lease(conn, lease.id, LeaseState::Active, now_ms, "granted").unwrap();
    let lowered = LeaseResize {
        at_ms: now_ms,
        from_cores: 8.0,
        to_cores: 3.0,
        cause: ResizeCause::MeasuredBelow,
        measured_cores: Some(2.3),
        from_ram_mb: None,
        to_ram_mb: None,
        measured_ram_mb: None,
    };
    repo::resize_lease(conn, lease.id, &lowered).unwrap();
    lease.id
}

#[tokio::test]
async fn test_answer_keep_from_the_user_undoes_the_lower_holds_and_tells_the_session() {
    let mut stored = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        stored = Some(lowered_long_run(conn));
    })
    .await;
    let id = stored.unwrap();

    let kept = daemon
        .answered(id, None, serde_json::json!({ "answer": "keep" }))
        .await;

    let resize = kept.resize.unwrap();
    assert_eq!(
        (resize.from_cores, resize.to_cores, resize.cause),
        (3.0, 8.0, ResizeCause::Kept)
    );
    assert_eq!(resize.measured_cores, None);
    assert_eq!(kept.lease.profile.cores, 8.0);
    assert_eq!(kept.lease.resize_hold, Some(ResizeHold::Held));
    assert_eq!(kept.pin, None);
    let notices = daemon.session_notices("alice").await;
    let causes: Vec<_> = notices
        .iter()
        .filter_map(|notice| notice.resize.map(|resize| resize.cause))
        .collect();
    assert_eq!(causes, [ResizeCause::MeasuredBelow, ResizeCause::Kept]);
    let stored = &daemon.leases("?session=alice").await[0];
    assert_eq!(stored.resize_hold, Some(ResizeHold::Held));
    assert_eq!(stored.resizes.len(), 2);
    daemon.stop().await;
}

#[tokio::test]
async fn test_answer_more_from_the_holder_grows_into_free_room_without_a_notice() {
    let mut stored = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        stored = Some(lowered_long_run(conn));
    })
    .await;
    let id = stored.unwrap();

    let more = daemon
        .answered(
            id,
            Some("alice"),
            serde_json::json!({ "answer": "more", "cores": 12.0 }),
        )
        .await;

    let resize = more.resize.unwrap();
    assert_eq!(
        (resize.from_cores, resize.to_cores, resize.cause),
        (3.0, 12.0, ResizeCause::AskedMore)
    );
    assert_eq!(more.lease.resize_hold, Some(ResizeHold::Held));
    // Its asked cores stay as they were, so its expected end does not stretch.
    assert_eq!(more.lease.asked_cores, Some(8.0));
    // Only allotd's own lower: the session answered, so it is not told of its answer.
    assert_eq!(daemon.session_notices("alice").await.len(), 1);

    // 16 cores less the 15% headroom leave 13.6: an ask for 20 takes what is left.
    let rest = daemon
        .answered(
            id,
            Some("alice"),
            serde_json::json!({ "answer": "more", "cores": 20.0 }),
        )
        .await;
    let to_cores = rest.resize.unwrap().to_cores;
    assert!((to_cores - 13.6).abs() < 1e-4, "{to_cores}");
    let none_left = daemon
        .answered(
            id,
            Some("alice"),
            serde_json::json!({ "answer": "more", "cores": 20.0 }),
        )
        .await;
    assert_eq!(none_left.resize, None);
    daemon.stop().await;
}

/// An active 8-core, 8 GB lease of alice's, `long run`, that started on 2 GB and that allotd
/// then resized to 3 cores and 3 GB.
fn resized_ram_run(conn: &mut SqliteConnection) -> LeaseId {
    let now_ms = now_ms();
    let draft = LeaseDraft {
        holder: alice(),
        kind: LeaseKind::Normal,
        class: None,
        profile: JobProfile {
            cores: 8.0,
            ram_mb: 8_192,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 3_600,
        },
        min_cores: 2.0,
        min_ram_mb: Some(1_024),
        declared_cores: None,
        label: "long run".into(),
        cwd: String::new(),
        requested_at_ms: now_ms,
        expires_at_ms: now_ms + 1,
        resize_hold: None,
        automatic: None,
    };
    let lease = repo::insert_lease(conn, &draft).unwrap();
    repo::transition_lease(conn, lease.id, LeaseState::Active, now_ms, "granted").unwrap();
    let granted = JobProfile {
        ram_mb: 2_048,
        ..lease.profile
    };
    repo::shrink_lease(conn, lease.id, &granted).unwrap();
    let resized = LeaseResize {
        at_ms: now_ms,
        from_cores: 8.0,
        to_cores: 3.0,
        cause: ResizeCause::MeasuredAbove,
        measured_cores: Some(2.3),
        from_ram_mb: Some(2_048),
        to_ram_mb: Some(3_072),
        measured_ram_mb: Some(2_400),
    };
    repo::resize_lease(conn, lease.id, &resized).unwrap();
    lease.id
}

/// The cores and RAM `answer` leaves the lease of [`resized_ram_run`] with, and its resize.
async fn answer_ram_run(answer: Value) -> ((f32, u64), LeaseResize) {
    let mut stored = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        stored = Some(resized_ram_run(conn));
    })
    .await;
    let answered = daemon.answered(stored.unwrap(), None, answer).await;
    let held = &daemon.leases("?session=alice").await[0];
    assert_eq!(held.profile, answered.lease.profile);
    assert_eq!(held.asked_ram_mb, Some(8_192));
    daemon.stop().await;
    let profile = answered.lease.profile;
    ((profile.cores, profile.ram_mb), answered.resize.unwrap())
}

#[tokio::test]
async fn test_answer_keep_restores_the_cores_and_ram_of_the_last_resize() {
    let (size, resize) = answer_ram_run(serde_json::json!({ "answer": "keep" })).await;
    assert_eq!(size, (8.0, 2_048));
    assert_eq!(
        (resize.from_ram_mb, resize.to_ram_mb, resize.cause),
        (Some(3_072), Some(2_048), ResizeCause::Kept)
    );
}

#[tokio::test]
async fn test_answer_more_raises_ram_to_the_asked_or_the_named_size() {
    let (size, resize) = answer_ram_run(serde_json::json!({ "answer": "more" })).await;
    assert_eq!(size, (8.0, 8_192));
    assert_eq!(
        (resize.from_ram_mb, resize.to_ram_mb, resize.measured_ram_mb),
        (Some(3_072), Some(8_192), None)
    );
    let named = serde_json::json!({ "answer": "more", "ram_mb": 12_000 });
    assert_eq!(answer_ram_run(named).await.0, (8.0, 12_000));
}

#[tokio::test]
async fn test_answer_more_grows_one_resource_when_the_other_has_its_size() {
    let same_cores = serde_json::json!({ "answer": "more", "cores": 3.0 });
    let (size, resize) = answer_ram_run(same_cores).await;
    assert_eq!(size, (3.0, 8_192));
    assert_eq!((resize.from_cores, resize.to_cores), (3.0, 3.0));
    let same_ram = serde_json::json!({ "answer": "more", "ram_mb": 3_072 });
    let (size, resize) = answer_ram_run(same_ram).await;
    assert_eq!(size, (8.0, 3_072));
    assert_eq!(resize.to_ram_mb, None);
}

/// A pin stores the job's RAM with its cores, over an older pin without any, and the job's next
/// lease reserves both.
#[tokio::test]
async fn test_answer_pin_stores_ram_and_the_next_lease_reserves_it() {
    let daemon = Daemon::start().await;
    let request = AcquireRequest {
        profile: ProfileSpec::Custom(JobProfile {
            cores: 8.0,
            ram_mb: 4_096,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 3_600,
        }),
        min_ram_mb: Some(1_024),
        ..long_run(alice(), "long run")
    };
    let acquire = || async {
        let response = send(daemon.post("/leases").json(&request)).await;
        response.json::<AcquireResponse>().await.unwrap()
    };
    // Without lowering, so the runs released here do not shrink the next ones.
    let pinned_cores = "[estimates]\nlower = false\n\n\
                        [[resize.pins]]\njob = 'long run|'\ncores = 6\n";
    daemon.write_config(pinned_cores);
    eventually("the pin of cores alone to be read", || async {
        let lease = acquire().await.lease;
        daemon.release(lease.id, "alice").await;
        (lease.profile.cores, lease.profile.ram_mb) == (6.0, 4_096)
    })
    .await;

    let first = acquire().await.lease;
    let body = serde_json::json!({ "answer": "pin", "ram_mb": 6_000 });
    let pinned = daemon.answered(first.id, None, body).await;
    let pin = pinned.pin.unwrap();
    assert_eq!((pin.cores, pin.ram_mb), (6.0, Some(6_000)));
    assert_eq!(pinned.lease.profile.ram_mb, 6_000);
    let file = fs::read_to_string(daemon.config_file()).unwrap();
    assert!(file.contains("ram_mb = 6000"), "{file}");
    daemon.release(first.id, "alice").await;

    let next = acquire().await;
    let lease = &next.lease;
    assert_eq!((lease.profile.cores, lease.profile.ram_mb), (6.0, 6_000));
    assert_eq!(lease.asked_ram_mb, Some(6_000));
    assert_eq!(lease.min_ram_mb, Some(1_024));
    assert_eq!(lease.resize_hold, Some(ResizeHold::Pinned));
    assert!(
        next.verdict
            .reasons
            .iter()
            .any(|reason| reason == "this job is pinned to 6 cores and 6000 MB RAM"),
        "{:?}",
        next.verdict.reasons
    );
    // Without a size the pin takes what the lease asked for.
    let body = serde_json::json!({ "answer": "pin", "cores": 5.0 });
    let pin = daemon.answered(lease.id, None, body).await.pin.unwrap();
    assert_eq!((pin.cores, pin.ram_mb), (5.0, Some(6_000)));
    daemon.stop().await;
}

#[tokio::test]
async fn test_answer_refuses_other_sessions_unknown_queued_and_unusable_requests() {
    let mut stored = None;
    let daemon = Daemon::start_with(Config::default(), |conn| {
        stored = Some(lowered_long_run(conn));
    })
    .await;
    let id = stored.unwrap();
    let keep = || serde_json::json!({ "answer": "keep" });

    let status = |response: Response| response.status();
    assert_eq!(
        status(daemon.answer(id, Some("bob"), keep()).await),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        status(daemon.answer(LeaseId(404), None, keep()).await),
        StatusCode::NOT_FOUND
    );
    let as_much = serde_json::json!({ "answer": "more", "cores": 3.0 });
    assert_eq!(
        status(daemon.answer(id, Some("alice"), as_much).await),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let negative = serde_json::json!({ "answer": "pin", "cores": -1.0 });
    assert_eq!(
        status(daemon.answer(id, None, negative).await),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let no_ram = serde_json::json!({ "answer": "more", "ram_mb": 0 });
    assert_eq!(
        status(daemon.answer(id, None, no_ram).await),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let unknown = serde_json::json!({ "answer": "later" });
    assert!(
        daemon
            .answer(id, None, unknown)
            .await
            .status()
            .is_client_error()
    );
    // 3 of 13.6 cores held, so bob's 8-core build starts; a second one queues behind it.
    daemon.acquire_build(bob(), 0).await;
    let queued = daemon.acquire_build(bob(), 0).await.lease;
    assert_eq!(queued.state, LeaseState::Queued);
    assert_eq!(
        status(daemon.answer(queued.id, None, keep()).await),
        StatusCode::CONFLICT
    );
    let benchmark = daemon
        .acquire_benchmark(holder("carol", CAROL_PID, 300), 0)
        .await;
    assert_eq!(
        status(daemon.answer(benchmark.lease.id, None, keep()).await),
        StatusCode::CONFLICT
    );
    // Nothing above changed the lease.
    let lease = &daemon.leases("?session=alice").await[0];
    assert_eq!((lease.profile.cores, lease.resize_hold), (3.0, None));
    daemon.stop().await;
}

/// A request for `long run` with an 8-core reservation that may start on 2.
fn long_run(holder: Holder, label: &str) -> AcquireRequest {
    AcquireRequest {
        holder,
        profile: ProfileSpec::Custom(JobProfile {
            cores: 8.0,
            ram_mb: 100,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 3_600,
        }),
        kind: LeaseKind::Normal,
        min_cores: Some(2.0),
        min_ram_mb: None,
        label: label.into(),
        cwd: None,
        wait_timeout_secs: 0,
        automatic: None,
    }
}

/// Binds `id` to a new 2-core child of `holder_pid`, which runs in the holder's job so its
/// measurement has no gap on Windows.
async fn run_two_cores(daemon: &Daemon, id: LeaseId, session: &str, holder_pid: u32, pid: u32) {
    let bound = daemon.bind(id, session, &format!("toolu_{pid}")).await;
    assert_eq!(bound.status(), StatusCode::NO_CONTENT);
    let job = {
        let mut machine = daemon.machine.lock().unwrap();
        let holder = machine
            .processes
            .iter_mut()
            .find(|process| process.pid == holder_pid)
            .unwrap();
        holder.job = Some((holder_pid, holder.start_time));
        holder.job
    };
    daemon.add_process(RawProcess {
        parent_pid: Some(holder_pid),
        name: "python.exe".into(),
        usage: ResourceUsage {
            cores: 2.0,
            ..ResourceUsage::default()
        },
        job,
        ..process(pid, u64::try_from(now_ms() / 1_000).unwrap())
    });
}

/// On a Mac at warning pressure with nearly all memory in use, 4,000 MB of it wired.
#[tokio::test]
async fn test_pinned_ram_is_not_cut_at_warning_memory_pressure() {
    let daemon = Daemon::start().await;
    {
        let mut machine = daemon.machine.lock().unwrap();
        machine.memory.used_mb = 30_000;
        machine.memory.reclaimable_mb = 26_000;
        machine.memory.pressure = Some(PressureLevel::Warning);
    }
    daemon.write_config("[[resize.pins]]\njob = 'long run|'\ncores = 6\nram_mb = 6000\n");
    daemon.wait_for_samples_after(now_ms(), 2).await;

    eventually("the pin to be read", || async {
        let response = send(daemon.post("/leases").json(&long_run(alice(), "long run"))).await;
        let lease = response.json::<AcquireResponse>().await.unwrap().lease;
        daemon.release(lease.id, "alice").await;
        (lease.state, lease.profile.ram_mb) == (LeaseState::Active, 6_000)
    })
    .await;
    daemon.stop().await;
}

/// The user pins a job from one run; its next run reserves the pin and is never lowered,
/// while an unpinned run beside it with the same use is.
#[tokio::test]
async fn test_pinned_job_is_not_lowered_on_its_next_run() {
    let daemon = Daemon::start().await;
    // In the file, so the pin's write keeps the quick resize checks.
    let quick = "[resize]\ndelay_secs = 0\ninterval_secs = 10\nwindow_secs = 10\n";
    daemon.write_config(quick);
    let first = send(daemon.post("/leases").json(&long_run(alice(), "long run"))).await;
    let first: AcquireResponse = first.json().await.unwrap();
    assert_eq!(first.lease.resize_hold, None);

    let pinned = daemon
        .answered(first.lease.id, None, serde_json::json!({ "answer": "pin" }))
        .await;

    let pin = pinned.pin.unwrap();
    assert_eq!((pin.job.as_str(), pin.cores), ("long run|", 8.0));
    assert_eq!(pinned.resize, None);
    assert_eq!(pinned.lease.resize_hold, Some(ResizeHold::Pinned));
    let file = fs::read_to_string(daemon.config_file()).unwrap();
    assert!(file.starts_with(quick), "{file}");
    assert!(file.contains("[[resize.pins]]"), "{file}");
    daemon.release(first.lease.id, "alice").await;

    let next = send(daemon.post("/leases").json(&long_run(alice(), "long run"))).await;
    let next: AcquireResponse = next.json().await.unwrap();
    assert_eq!(next.lease.state, LeaseState::Active);
    assert_eq!(next.lease.profile.cores, 8.0);
    assert_eq!(next.lease.resize_hold, Some(ResizeHold::Pinned));
    assert!(
        next.verdict
            .reasons
            .iter()
            .any(|reason| reason == "this job is pinned to 8 cores and 100 MB RAM"),
        "{:?}",
        next.verdict.reasons
    );
    let control = send(daemon.post("/leases").json(&long_run(bob(), "other run"))).await;
    let control: AcquireResponse = control.json().await.unwrap();
    assert_eq!(control.lease.state, LeaseState::Active);
    run_two_cores(&daemon, next.lease.id, "alice", ALICE_PID, 7_400).await;
    run_two_cores(&daemon, control.lease.id, "bob", BOB_PID, 7_500).await;

    let lease_of = |id: LeaseId| {
        let daemon = &daemon;
        async move {
            daemon
                .leases("?state=active")
                .await
                .into_iter()
                .find(|lease| lease.id == id)
                .unwrap()
        }
    };
    let deadline = Instant::now() + Duration::from_secs(25);
    while lease_of(control.lease.id).await.resizes.is_empty() {
        assert!(
            Instant::now() < deadline,
            "the unpinned run was never lowered"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let pinned_run = lease_of(next.lease.id).await;
    assert!(pinned_run.resizes.is_empty(), "{:?}", pinned_run.resizes);
    assert_eq!(pinned_run.profile.cores, 8.0);
    daemon.stop().await;
}

/// A small custom request that fits beside any background load, as a typed body.
fn small_request(holder: Holder, automatic: Option<AutomaticCall>) -> AcquireRequest {
    AcquireRequest {
        holder,
        profile: ProfileSpec::Custom(JobProfile {
            cores: 0.5,
            ram_mb: 100,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 30,
        }),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: None,
        label: "cargo build".into(),
        cwd: Some(r"E:\work\app".into()),
        wait_timeout_secs: 0,
        automatic,
    }
}

#[tokio::test]
async fn test_acquire_with_an_automatic_call_stores_and_reports_it_and_acts_as_any_lease() {
    let daemon = Daemon::start().await;
    let call = AutomaticCall::new("toolu_a");
    let request = small_request(alice(), Some(call.clone()));
    let response = send(daemon.post("/leases").json(&request)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let lease = response.json::<AcquireResponse>().await.unwrap().lease;
    assert_eq!(lease.state, LeaseState::Active);
    assert_eq!(lease.automatic, Some(call.clone()));

    let stored = daemon.leases("?state=active").await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].automatic, Some(call));
    let raw = daemon.get("/leases?state=active").await;
    let raw: Value = raw.json().await.unwrap();
    assert_eq!(raw["leases"][0]["automatic"]["tool_use_id"], "toolu_a");

    // A heartbeat and a release do what they do for any lease.
    assert_eq!(
        daemon.heartbeat(lease.id, "alice").await.status(),
        StatusCode::OK
    );
    let released = daemon.release_response(lease.id, "alice").await;
    assert_eq!(released.lease.state, LeaseState::Released);
    assert_eq!(released.lease.end_cause, Some(EndCause::Released));
    assert_eq!(
        released.lease.automatic,
        Some(AutomaticCall::new("toolu_a"))
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_acquire_from_an_old_client_gives_the_lease_it_always_did() {
    let daemon = Daemon::start().await;
    // The body of a client that has never heard of `automatic`, as text and as a typed request
    // with the field left out.
    let mut old_body = serde_json::to_value(small_request(alice(), None)).unwrap();
    assert!(old_body.get("automatic").is_none(), "{old_body}");
    old_body.as_object_mut().unwrap().remove("automatic");
    let answer = send(daemon.post("/leases").json(&old_body)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let old: Value = answer.json().await.unwrap();
    assert!(old["lease"].get("automatic").is_none(), "{old}");

    let new_body = serde_json::to_value(small_request(bob(), None)).unwrap();
    let new: Value = send(daemon.post("/leases").json(&new_body))
        .await
        .json()
        .await
        .unwrap();
    assert!(new["lease"].get("automatic").is_none(), "{new}");

    // Everything but what differs by session, ID and time is the same.
    let shape = |response: &Value| {
        let mut lease = response["lease"].clone();
        let object = lease.as_object_mut().unwrap();
        for key in [
            "id",
            "holder",
            "requested_at_ms",
            "granted_at_ms",
            "expires_at_ms",
        ] {
            object.remove(key);
        }
        (lease, response["verdict"].clone())
    };
    assert_eq!(shape(&old), shape(&new));
    daemon.stop().await;
}

#[tokio::test]
async fn test_acquire_refuses_an_automatic_request_that_cannot_be_matched_to_its_call() {
    let daemon = Daemon::start().await;
    let blank = AutomaticCall::new("  ");
    let with_task = AutomaticCall {
        tool_use_id: "toolu_a".into(),
        background_task_id: Some("bash_7".into()),
        agent_id: None,
    };
    let mut benchmark = small_request(alice(), Some(AutomaticCall::new("toolu_b")));
    benchmark.kind = LeaseKind::BenchmarkExclusive;
    let cases = [
        small_request(alice(), Some(blank)),
        small_request(alice(), Some(with_task)),
        benchmark,
    ];
    for request in cases {
        let response = send(daemon.post("/leases").json(&request)).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{request:?}"
        );
    }
    assert!(daemon.leases("").await.is_empty());
    daemon.stop().await;
}
