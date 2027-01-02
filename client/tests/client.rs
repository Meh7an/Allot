//! The client against a real in-process daemon with a fake sampler.

use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(unix)]
use std::{path::Path, process::Command};

use allot_client::{
    BlockingClient, Client, ClientError, ClientOptions, DEFAULT_CONNECT_TIMEOUT,
    DEFAULT_REQUEST_TIMEOUT, DaemonStart, SpawnOptions, TokenSource,
};
use allot_core::sampler::{RawProcess, RawSample, Sampler};
use allot_shared::{
    api::{
        AcquireRequest, AnswerRequest, BindRequest, CallEndedRequest, CallNotStartedRequest,
        CanFitRequest, LeaseQuery, ProfileSpec, ResizeAnswer, StopRequest,
    },
    config::Config,
    paths::Paths,
    stop::{StopRecord, StoppedBy},
    types::{
        AutomaticCall, EndCause, Holder, JobClass, LeaseKind, LeaseState, MemStats, ResizeCause,
        ResizeHold, ResourceUsage, SessionKey,
    },
    ui::NoticeKind,
};
use allotd::{DaemonOptions, Maintenance, Scopes, UpdateOptions, db::open_pool};
use tempfile::TempDir;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::JoinHandle,
};

const TOKEN: &str = "client-test-token";
const HOLDER_PID: u32 = 4_242;

struct FakeSampler(Arc<Mutex<RawSample>>);

impl Sampler for FakeSampler {
    fn sample(&mut self) -> allot_shared::Result<RawSample> {
        Ok(self.0.lock().unwrap().clone())
    }
}

fn machine() -> RawSample {
    RawSample {
        taken_at_ms: 0,
        cpu_total_pct: 0.0,
        per_core_pct: vec![0.0; 16],
        memory: MemStats {
            total_mb: 32_768,
            used_mb: 4_000,
            available_mb: 28_768,
            commit_used_mb: 6_000,
            commit_limit_mb: 65_536,
            reclaimable_mb: 0,
            pressure: None,
        },
        processes: vec![RawProcess {
            pid: HOLDER_PID,
            parent_pid: None,
            name: "claude.exe".into(),
            exe: None,
            start_time: 100,
            usage: ResourceUsage::default(),
            job: None,
            session_id: None,
            shell: None,
        }],
        gpus: vec![],
        drives: vec![],
    }
}

fn holder() -> Holder {
    Holder {
        session: SessionKey("session one".into()),
        pid: HOLDER_PID,
        pid_start_time: 100,
    }
}

/// A `cpu_heavy` build that cannot start on fewer than its 8 cores, so a second one queues.
fn build_request(wait_timeout_secs: u64) -> AcquireRequest {
    AcquireRequest {
        holder: holder(),
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        min_cores: Some(8.0),
        min_ram_mb: None,
        kind: LeaseKind::Normal,
        label: "cargo build".into(),
        cwd: Some(r"E:\work\app".into()),
        wait_timeout_secs,
        automatic: None,
    }
}

fn options(addr: SocketAddr, token: TokenSource) -> ClientOptions {
    ClientOptions {
        base_url: format!("http://{addr}"),
        token,
        connect_timeout: DEFAULT_CONNECT_TIMEOUT,
        request_timeout: DEFAULT_REQUEST_TIMEOUT,
        spawn: None,
        stop_file: None,
    }
}

/// An address nothing listens on.
async fn closed_addr() -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    wait_until_refused(addr).await;
    addr
}

/// Waits until `addr`, whose listener the test dropped, refuses connections. Another test that
/// starts a process forks this one, and until that child execs it holds a copy of every socket,
/// so the port still takes a connection and then resets it. Unix only: Windows copies no socket
/// into a child here, and takes seconds to refuse a connection.
async fn wait_until_refused(addr: SocketAddr) {
    if cfg!(windows) {
        return;
    }
    for _ in 0..500 {
        match TcpStream::connect(addr).await {
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => return,
            _ => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    panic!("{addr} still takes connections");
}

struct Daemon {
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    server: JoinHandle<()>,
    _dir: TempDir,
}

impl Daemon {
    async fn start() -> Self {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let sampled = Arc::new(Mutex::new(machine()));
        let options = DaemonOptions {
            config: Config::default(),
            token: TOKEN.into(),
            token_file: None,
            pool,
            sampler: Box::new(move || Ok(Box::new(FakeSampler(sampled)) as Box<dyn Sampler>)),
            sample_interval: Duration::from_millis(20),
            maintenance: Maintenance::default(),
            scopes: Scopes::disabled(),
            stop_file: None,
            updates: UpdateOptions::inert(dir.path()),
            #[cfg(target_os = "linux")]
            bus: allotd::bus::PanelBus::Off,
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let shutdown = async {
                let _ = stopped.await;
            };
            allotd::serve(listener, options, shutdown).await.unwrap();
        });
        let daemon = Self {
            addr,
            stop: Some(stop),
            server,
            _dir: dir,
        };
        let client = daemon.client();
        for _ in 0..300 {
            if client.snapshot().await.is_ok() {
                return daemon;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the daemon never produced a snapshot");
    }

    fn client(&self) -> Client {
        Client::new(options(self.addr, TokenSource::Fixed(TOKEN.into()))).unwrap()
    }

    async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.server.await.unwrap();
        wait_until_refused(self.addr).await;
    }
}

/// A second handle on the listener stands for the copy a forked child holds.
#[cfg(unix)]
#[tokio::test]
async fn test_wait_until_refused_outlasts_a_copy_of_the_listener() {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let copy = listener.try_clone().unwrap();
    drop(listener);

    let waiting = tokio::spawn(wait_until_refused(addr));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished());
    drop(copy);
    waiting.await.unwrap();
}

#[tokio::test]
async fn test_client_reads_health_snapshot_and_sessions() {
    let daemon = Daemon::start().await;
    let client = daemon.client();

    assert_eq!(client.health().await.unwrap().pid, std::process::id());
    assert_eq!(client.snapshot().await.unwrap().cpu.logical_cores, 16);
    client.register_session(&holder()).await.unwrap();
    for _ in 0..300 {
        if !client.sessions().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let sessions = client.sessions().await.unwrap();
    assert_eq!(sessions[0].holder, holder());
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_lease_lifecycle() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let session = holder().session;

    let request = CanFitRequest {
        profile: ProfileSpec::Class(JobClass::CpuHeavy),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: None,
        label: Some("cargo build".into()),
        cwd: Some(r"E:\work\app".into()),
    };
    assert!(client.can_fit(&request).await.unwrap().fits);

    let acquired = client.acquire(&build_request(0)).await.unwrap();
    assert_eq!(acquired.lease.state, LeaseState::Active);
    let id = acquired.lease.id;

    let mine = LeaseQuery {
        session: Some(session.clone()),
        state: Some(LeaseState::Active),
    };
    assert_eq!(client.leases(&mine).await.unwrap()[0].id, id);
    assert_eq!(
        client.heartbeat(id, &session).await.unwrap().state,
        LeaseState::Active
    );
    let waited = client.wait(id, &session, 5).await.unwrap();
    assert_eq!(waited.lease.state, LeaseState::Active);
    let released = client.release(id, &session).await.unwrap();
    assert_eq!(released.lease.state, LeaseState::Released);
    assert_eq!(released.noise, None);
    assert!(client.leases(&mine).await.unwrap().is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_binds_kills_removes_and_delivers_notices() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let session = holder().session;

    let active = client.acquire(&build_request(0)).await.unwrap().lease;
    assert_eq!(active.state, LeaseState::Active);
    let report = BindRequest {
        tool_use_id: "toolu_01Client".into(),
        command: Some("cargo build".into()),
    };
    client.bind(active.id, &session, &report).await.unwrap();
    let queued = client.acquire(&build_request(0)).await.unwrap().lease;
    assert_eq!(queued.state, LeaseState::Queued);

    let removed = client.remove(queued.id).await.unwrap();
    assert_eq!(removed.lease.end_cause, Some(EndCause::Removed));
    // No sample has shown the command's process, so nothing is terminated.
    let killed = client.kill(active.id).await.unwrap();
    assert_eq!(killed.lease.end_cause, Some(EndCause::Killed));
    assert!(killed.terminated.is_empty());
    assert!(killed.untouched_reason.is_some());

    let ids: Vec<_> = client
        .notices(&session)
        .await
        .unwrap()
        .iter()
        .map(|notice| notice.lease_id)
        .collect();
    // Oldest first: the removal happened before the kill.
    assert_eq!(ids, [queued.id, active.id]);
    assert!(client.mark_delivered(active.id, &session).await.unwrap());
    assert!(!client.mark_delivered(active.id, &session).await.unwrap());
    let pending = client.session_notices(&session).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, NoticeKind::Removed);
    let id = pending[0].id;
    assert!(
        client
            .mark_session_notice_delivered(id, &session)
            .await
            .unwrap()
    );
    assert!(
        !client
            .mark_session_notice_delivered(id, &session)
            .await
            .unwrap()
    );
    assert!(client.notices(&session).await.unwrap().is_empty());
    let state = client.ui_state().await.unwrap();
    assert_eq!(state.service.pid, std::process::id());
    assert_eq!(state.notices.len(), 2);
    assert_eq!(state.session_notices.len(), 2);
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_answers_a_resize_as_the_holder_or_the_user() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let session = holder().session;
    let lease = client.acquire(&build_request(0)).await.unwrap().lease;
    assert_eq!(lease.state, LeaseState::Active);

    let more = AnswerRequest {
        answer: ResizeAnswer::More,
        cores: Some(10.0),
        ram_mb: None,
    };
    let answered = client
        .answer(lease.id, Some(&session), &more)
        .await
        .unwrap();
    let resize = answered.resize.unwrap();
    assert_eq!(
        (resize.from_cores, resize.to_cores, resize.cause),
        (8.0, 10.0, ResizeCause::AskedMore)
    );
    assert_eq!(answered.lease.resize_hold, Some(ResizeHold::Held));
    assert_eq!(answered.pin, None);

    let stranger = SessionKey("session two".into());
    let error = client
        .answer(lease.id, Some(&stranger), &more)
        .await
        .unwrap_err();
    assert!(
        matches!(error, ClientError::Http { status: 403, .. }),
        "{error:?}"
    );
    let keep = AnswerRequest {
        answer: ResizeAnswer::Keep,
        cores: None,
        ram_mb: None,
    };
    let kept = client.answer(lease.id, None, &keep).await.unwrap();
    assert_eq!((kept.resize, kept.lease.profile.cores), (None, 10.0));
    let pin = AnswerRequest {
        answer: ResizeAnswer::Pin,
        cores: None,
        ram_mb: None,
    };
    let error = client.answer(lease.id, None, &pin).await.unwrap_err();
    assert!(
        matches!(error, ClientError::Http { status: 409, .. }),
        "{error:?}"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_reads_empty_history_with_an_encoded_fingerprint() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    assert!(client.history().await.unwrap().is_empty());
    let runs = client
        .history_runs(r"cargo build -p a&b|e:\work\app", Some(5))
        .await
        .unwrap();
    assert!(runs.is_empty());
    let with_stats = client
        .history_runs_with_stats(r"cargo build -p a&b|e:\work\app", None)
        .await
        .unwrap();
    assert_eq!((with_stats.runs.len(), with_stats.stats), (0, None));
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_maps_error_statuses() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let id = client.acquire(&build_request(0)).await.unwrap().lease.id;

    let stranger = SessionKey("someone else".into());
    let error = client.heartbeat(id, &stranger).await.unwrap_err();
    assert_eq!(error.status(), Some(403));
    assert!(!error.is_unreachable());

    let wrong = Client::new(options(daemon.addr, TokenSource::Fixed("wrong".into()))).unwrap();
    assert_eq!(wrong.snapshot().await.unwrap_err().status(), Some(401));
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_sends_an_automatic_call_and_reads_it_back() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let request = AcquireRequest {
        automatic: Some(AutomaticCall::new("toolu_01Auto")),
        ..build_request(0)
    };
    let lease = client.acquire(&request).await.unwrap().lease;
    assert_eq!(lease.automatic, Some(AutomaticCall::new("toolu_01Auto")));

    let leases = client.leases(&LeaseQuery::default()).await.unwrap();
    assert_eq!(leases[0].automatic, lease.automatic);
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_end_signals_reach_the_daemon() {
    let daemon = Daemon::start().await;
    let client = daemon.client();
    let session = holder().session;
    let request = AcquireRequest {
        automatic: Some(AutomaticCall::new("toolu_01Client")),
        ..build_request(0)
    };
    let id = client.acquire(&request).await.unwrap().lease.id;
    let ended = CallEndedRequest {
        session: session.clone(),
        tool_use_id: "toolu_01Client".into(),
        background_task_id: Some("bash_7".into()),
    };
    client.end_call(&ended).await.unwrap();
    let left = client.leases(&LeaseQuery::default()).await.unwrap();
    let call = left[0].automatic.as_ref().unwrap();
    assert_eq!(call.background_task_id.as_deref(), Some("bash_7"));
    let not_started = CallNotStartedRequest {
        session: session.clone(),
        tool_use_id: None,
    };
    client.call_not_started(&not_started).await.unwrap();
    let stop = StopRequest {
        session: session.clone(),
        agent_id: None,
        background_task_ids: vec!["bash_7".into()],
    };
    client.calls_stopped(&stop).await.unwrap();
    let ended = CallEndedRequest {
        background_task_id: None,
        ..ended
    };
    client.end_call(&ended).await.unwrap();
    let released = client.release(id, &session).await.unwrap();
    assert!(released.already_ended);
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_without_daemon_is_unreachable() {
    let addr = closed_addr().await;
    let client = Client::new(options(addr, TokenSource::Fixed(TOKEN.into()))).unwrap();
    let error = client.snapshot().await.unwrap_err();
    assert!(error.is_unreachable(), "{error}");
    assert!(client.health().await.unwrap_err().is_unreachable());
}

#[tokio::test]
async fn test_client_missing_token_file_counts_as_unreachable() {
    let daemon = Daemon::start().await;
    let missing = PathBuf::from("does-not-exist").join("token");
    let client = Client::new(options(daemon.addr, TokenSource::File(missing))).unwrap();
    let error = client.snapshot().await.unwrap_err();
    assert!(matches!(error, ClientError::NoToken(_)), "{error}");
    assert!(error.is_unreachable());
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_reads_token_from_file() {
    let daemon = Daemon::start().await;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("token");
    std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
    let client = Client::new(options(daemon.addr, TokenSource::File(path))).unwrap();
    assert!(client.snapshot().await.is_ok());
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_rereads_a_replaced_token_file_after_a_401() {
    let daemon = Daemon::start().await;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("token");
    std::fs::write(&path, "stale").unwrap();
    let client = Client::new(options(daemon.addr, TokenSource::File(path.clone()))).unwrap();
    let error = client.snapshot().await.unwrap_err();
    assert_eq!(error.status(), Some(401));
    assert!(error.to_string().contains("token file"), "{error}");

    std::fs::write(&path, TOKEN).unwrap();
    assert!(client.snapshot().await.is_ok());
    daemon.stop().await;
}

#[tokio::test]
async fn test_client_never_resends_a_request_the_daemon_dropped() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let dropper = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            drop(stream);
        }
    });
    let mut options = options(addr, TokenSource::Fixed(TOKEN.into()));
    // Sending the acquire again would start this and fail with `Spawn` instead.
    options.spawn = Some(SpawnOptions {
        daemon_exe: PathBuf::from("Z:\\no\\such\\allotd.exe"),
        ready_timeout: Duration::from_millis(200),
    });
    let client = Client::new(options).unwrap();

    let error = client.acquire(&build_request(0)).await.unwrap_err();
    assert!(matches!(error, ClientError::Interrupted { .. }), "{error}");
    assert!(error.is_unreachable() && !error.is_unsent());
    dropper.abort();
}

#[tokio::test]
async fn test_client_spawn_failure_is_reported() {
    let addr = closed_addr().await;
    let mut options = options(addr, TokenSource::Fixed(TOKEN.into()));
    options.spawn = Some(SpawnOptions {
        daemon_exe: PathBuf::from("Z:\\no\\such\\allotd.exe"),
        ready_timeout: Duration::from_millis(200),
    });
    let client = Client::new(options).unwrap();
    let error = client.snapshot().await.unwrap_err();
    assert!(matches!(error, ClientError::Spawn(_)), "{error}");
}

#[tokio::test]
async fn test_ensure_running_sees_a_running_daemon() {
    let daemon = Daemon::start().await;
    let started = daemon.client().ensure_running().await.unwrap();
    assert_eq!(started, DaemonStart::AlreadyRunning);
    daemon.stop().await;
}

#[tokio::test]
async fn test_shutdown_stops_the_daemon() {
    let daemon = Daemon::start().await;
    daemon.client().shutdown().await.unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(5), daemon.server).await;
    stopped.unwrap().unwrap();
}

#[tokio::test]
async fn test_blocking_client_works_outside_the_runtime() {
    let daemon = Daemon::start().await;
    let options = options(daemon.addr, TokenSource::Fixed(TOKEN.into()));
    let state = tokio::task::spawn_blocking(move || {
        let client = BlockingClient::new(options).unwrap();
        let lease = client.acquire(&build_request(0)).unwrap().lease;
        client
            .release(lease.id, &holder().session)
            .unwrap()
            .lease
            .state
    })
    .await
    .unwrap();
    assert_eq!(state, LeaseState::Released);
    daemon.stop().await;
}

/// A client as a session's `allot-mcp` builds it: it starts allotd when it is down, and reads
/// the stop record in `stop_dir`. The allotd it would start does not exist, so an attempt to
/// start one fails with `Spawn`, never with `Stopped`.
fn session_client(addr: SocketAddr, stop_dir: &TempDir) -> Client {
    let mut options = options(addr, TokenSource::Fixed(TOKEN.into()));
    options.spawn = Some(SpawnOptions {
        daemon_exe: PathBuf::from("Z:\\no\\such\\allotd.exe"),
        ready_timeout: Duration::from_millis(200),
    });
    options.stop_file = Some(stop_dir.path().join("stopped.json"));
    Client::new(options).unwrap()
}

#[test]
fn test_installed_options_survive_an_invalid_config_file() {
    let home = TempDir::new().unwrap();
    let paths = Paths::under(home.path());
    std::fs::create_dir_all(paths.root()).unwrap();
    let options_for = |text: &str| {
        std::fs::write(paths.config_file(), text).unwrap();
        ClientOptions::installed(&paths, false).base_url
    };
    // allotd keeps running on its last good config, so the client still finds its port.
    let typo = "[daemon]\nport = 48100\n[leases]\nheartbeat_ttl_secs = 0\n";
    assert_eq!(options_for(typo), "http://127.0.0.1:48100");
    let default_port = Config::default().daemon.port;
    assert_eq!(
        options_for("[daemon\nport = 48100\n"),
        format!("http://127.0.0.1:{default_port}")
    );
}

#[tokio::test]
async fn test_stopped_allotd_stays_stopped_for_a_new_session() {
    let daemon = Daemon::start().await;
    let addr = daemon.addr;
    let stop_dir = TempDir::new().unwrap();
    let stopper = session_client(addr, &stop_dir);

    // `allot daemon stop`: the record first, then the shutdown.
    assert!(stopper.record_stop(StoppedBy::Cli).unwrap());
    stopper.shutdown().await.unwrap();
    daemon.stop().await;

    let session = session_client(addr, &stop_dir);
    let error = session.acquire(&build_request(0)).await.unwrap_err();
    let ClientError::Stopped(record) = &error else {
        panic!("expected Stopped, got {error}");
    };
    assert_eq!(record.by, StoppedBy::Cli);
    assert!(error.is_unreachable() && error.is_unsent());
    assert!(
        error
            .to_string()
            .contains("the user stopped it with `allot daemon stop`"),
        "{error}"
    );
    let error = session.ensure_running().await.unwrap_err();
    assert!(matches!(error, ClientError::Stopped(_)), "{error}");
    assert!(session.health().await.unwrap_err().is_unreachable());
    assert!(session.stop_record().is_some());
}

#[tokio::test]
async fn test_start_clears_the_stop_record_and_sessions_lease_again() {
    let stop_dir = TempDir::new().unwrap();
    let record = StopRecord::now(StoppedBy::Panel);
    record.write(&stop_dir.path().join("stopped.json")).unwrap();
    // Started by hand or from a panel, while the record still exists.
    let daemon = Daemon::start().await;
    let session = session_client(daemon.addr, &stop_dir);
    assert!(session.stop_record().is_some());
    let lease = session.acquire(&build_request(0)).await.unwrap().lease;
    session.release(lease.id, &holder().session).await.unwrap();

    // `allot daemon start`: clear the record, then make sure allotd runs.
    let starter = session_client(daemon.addr, &stop_dir);
    assert!(starter.clear_stop_record().unwrap());
    assert_eq!(
        starter.ensure_running().await.unwrap(),
        DaemonStart::AlreadyRunning
    );

    assert!(session.stop_record().is_none());
    assert!(!stop_dir.path().join("stopped.json").exists());
    daemon.stop().await;

    // With the record gone, a session tries to start allotd again.
    let error = session.snapshot().await.unwrap_err();
    assert!(matches!(error, ClientError::Spawn(_)), "{error}");
}

#[tokio::test]
async fn test_record_stop_writes_nothing_before_allotd_ever_ran() {
    let home = TempDir::new().unwrap();
    let mut options = options(closed_addr().await, TokenSource::Fixed(TOKEN.into()));
    options.stop_file = Some(home.path().join(".allot").join("stopped.json"));
    let client = Client::new(options).unwrap();

    assert!(!client.record_stop(StoppedBy::Cli).unwrap());
    assert!(client.stop_record().is_none());
}

/// Writes an executable script from a process of its own. A write handle held here could be
/// copied into a child another test forks, and Linux does not run a file open for writing.
#[cfg(unix)]
fn write_script(path: &Path, text: &str) {
    let written = Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status()
        .unwrap();
    assert!(written.success());
}

/// The client starts a stand-in for allotd, a script that reports its directory and PID and
/// then waits; it never answers, so the client gives up after the ready timeout.
#[cfg(unix)]
#[tokio::test]
async fn test_client_starts_allotd_in_its_own_session_and_reaps_it() {
    use std::{fs, time::Instant};

    let dir = TempDir::new().unwrap();
    let report = dir.path().join("report");
    let script = dir.path().join("allotd");
    write_script(
        &script,
        &format!(
            "#!/bin/sh\npwd > '{0}.tmp'\necho $$ >> '{0}.tmp'\nmv '{0}.tmp' '{0}'\n\
             exec tail -f /dev/null\n",
            report.display()
        ),
    );
    let mut options = options(closed_addr().await, TokenSource::Fixed(TOKEN.into()));
    options.spawn = Some(SpawnOptions {
        daemon_exe: script,
        ready_timeout: Duration::from_millis(500),
    });

    let error = Client::new(options).unwrap().ensure_running().await;
    // Any other `Spawn` reason means the script never ran.
    assert!(
        matches!(&error, Err(ClientError::Spawn(reason)) if reason.contains("did not answer")),
        "{error:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !report.exists() {
        assert!(Instant::now() < deadline, "the stand-in never reported");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let text = fs::read_to_string(&report).unwrap();
    let (cwd, pid) = text.trim().split_once('\n').unwrap();
    let pid: libc::pid_t = pid.parse().unwrap();

    // SAFETY: getsid only reads; the signal goes to the stand-in this test started.
    let (session, own_session) = unsafe { (libc::getsid(pid), libc::getsid(0)) };
    assert_eq!(cwd, "/");
    assert_eq!(session, pid, "the stand-in leads a session of its own");
    assert_ne!(session, own_session);
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    // A zombie still takes signal 0, so this also checks that the client reaped it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(Instant::now() < deadline, "the stand-in was not reaped");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
