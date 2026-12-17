//! Typed client for the `allotd` daemon API, shared by the MCP server, hook, and CLI.
//!
//! [`Client`] is async; [`BlockingClient`] wraps it for callers without a runtime. Both can
//! start the daemon in the background when it is not running and retry once.

mod blocking;
mod error;
mod spawn;

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, AnswerRequest, AnswerResponse, BindRequest,
        CallEndedRequest, CallNotStartedRequest, CanFitRequest, DeliveredResponse, GuardRequest,
        HealthResponse, HeartbeatResponse, HistoryResponse, HistoryRunsResponse, JobSummary,
        KillResponse, LeaseQuery, LeasesResponse, NoticesResponse, RegisterSessionRequest,
        ReleaseResponse, RemoveResponse, SessionNoticesResponse, SessionsResponse, SettingsPatch,
        SettingsState, StopRequest, Verdict, WaitRequest,
    },
    config::Config,
    paths::Paths,
    platform::DAEMON_LOG_TEXT,
    stop::{StopRecord, StoppedBy},
    types::{Holder, JobRun, Lease, LeaseId, NoticeId, SessionKey, SessionUsage, Snapshot},
    ui::{Notice, SessionNotice, UiState},
};
use reqwest::{RequestBuilder, Response};
use serde::de::DeserializeOwned;

pub use crate::{
    blocking::BlockingClient,
    error::ClientError,
    spawn::{SpawnOptions, running_exe},
};

/// Result of a client call.
pub type Result<T> = std::result::Result<T, ClientError>;

/// The connect timeout [`ClientOptions::discover`] uses.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// The request timeout [`ClientOptions::discover`] uses.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const READY_POLL: Duration = Duration::from_millis(100);
// A kill terminates the tree in up to three sweeps, waiting for each process to exit.
const KILL_WAIT: Duration = Duration::from_secs(30);

/// Where the bearer token comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenSource {
    /// A known token, for tests.
    Fixed(String),
    /// The daemon's token file, read when first needed and again after starting allotd.
    File(PathBuf),
}

/// How a [`Client`] reaches the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientOptions {
    /// For example `http://127.0.0.1:47823`.
    pub base_url: String,
    /// The bearer token.
    pub token: TokenSource,
    /// Timeout for opening the connection.
    pub connect_timeout: Duration,
    /// Timeout for every request; acquire adds its own wait on top.
    pub request_timeout: Duration,
    /// Start allotd and retry once when it is unreachable; `None` never starts it.
    pub spawn: Option<SpawnOptions>,
    /// The stop record. While it exists the client never starts allotd, and a request allotd
    /// did not receive fails with [`ClientError::Stopped`]; `None` ignores it.
    pub stop_file: Option<PathBuf>,
}

impl ClientOptions {
    /// Options for the local install: the port from `config.toml` and the token file under
    /// `~/.allot/` (`%USERPROFILE%\.allot\` on Windows), as [`Self::installed`] finds them.
    ///
    /// # Errors
    ///
    /// Fails when the home directory variable is unset.
    pub fn discover(auto_spawn: bool) -> Result<Self> {
        Ok(Self::installed(&Paths::from_env()?, auto_spawn))
    }

    /// Options for the install at `paths`, with the port from its `config.toml`.
    ///
    /// An invalid file does not lock the client out: allotd keeps running on the config it
    /// last accepted, so the client dials the file's `daemon.port` while that is still valid,
    /// else the default port, and says so on stderr.
    pub fn installed(paths: &Paths, auto_spawn: bool) -> Self {
        let path = paths.config_file();
        let config = Config::load(&path).unwrap_or_else(|error| {
            let mut config = Config::default();
            if let Some(port) = Config::port_in(&path) {
                config.daemon.port = port;
            }
            eprintln!("warning: {error}; using port {}", config.daemon.port);
            config
        });
        Self::local(paths, &config, auto_spawn)
    }

    /// Options for an install at `paths` with an already loaded `config`, with the default
    /// timeouts and the install's stop record.
    pub fn local(paths: &Paths, config: &Config, auto_spawn: bool) -> Self {
        Self {
            base_url: format!("http://127.0.0.1:{}", config.daemon.port),
            token: TokenSource::File(paths.token_file()),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            spawn: auto_spawn.then(SpawnOptions::beside_current_exe),
            stop_file: Some(paths.stop_file()),
        }
    }
}

/// Whether [`Client::ensure_running`] had to start the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonStart {
    /// It was already answering.
    AlreadyRunning,
    /// It was started and is now answering.
    Started,
}

/// Async client for every daemon endpoint.
#[derive(Debug)]
pub struct Client {
    http: reqwest::Client,
    options: ClientOptions,
    token: Mutex<Option<String>>,
}

impl Client {
    /// A client with `options`.
    ///
    /// # Errors
    ///
    /// Fails when the HTTP client cannot be built.
    pub fn new(options: ClientOptions) -> Result<Self> {
        // Per-request timeouts (acquire's wait) override this client-wide default.
        let http = reqwest::Client::builder()
            .connect_timeout(options.connect_timeout)
            .timeout(options.request_timeout)
            .build()
            .map_err(|error| ClientError::Setup(error.to_string()))?;
        Ok(Self {
            http,
            options,
            token: Mutex::new(None),
        })
    }

    /// A client for the local install, see [`ClientOptions::discover`].
    ///
    /// # Errors
    ///
    /// Fails when the local configuration cannot be read.
    pub fn discover(auto_spawn: bool) -> Result<Self> {
        Self::new(ClientOptions::discover(auto_spawn)?)
    }

    /// The daemon's base URL.
    pub fn base_url(&self) -> &str {
        &self.options.base_url
    }

    /// `GET /health`, which needs no token. Never starts the daemon.
    ///
    /// # Errors
    ///
    /// [`ClientError::Unreachable`] when the daemon is not running.
    pub async fn health(&self) -> Result<HealthResponse> {
        let url = self.url("/health");
        let response = self.http.get(&url).send().await;
        let response = response.map_err(|error| transport_error(&url, &error))?;
        decode(checked(response).await?).await
    }

    /// The stop record, when the options name one and it exists.
    pub fn stop_record(&self) -> Option<StopRecord> {
        self.options.stop_file.as_deref().and_then(StopRecord::read)
    }

    /// Writes a stop record of a stop by `by` now, so no client starts allotd again. Returns
    /// `false`, writing nothing, when the options name no record or its folder does not exist
    /// yet, which means allotd never ran here.
    ///
    /// # Errors
    ///
    /// [`ClientError::Local`] when the record cannot be written.
    pub fn record_stop(&self, by: StoppedBy) -> Result<bool> {
        let Some(path) = &self.options.stop_file else {
            return Ok(false);
        };
        if !path.parent().is_some_and(Path::is_dir) {
            return Ok(false);
        }
        StopRecord::now(by).write(path)?;
        Ok(true)
    }

    /// Removes the stop record, so the client starts allotd again when it needs it. Returns
    /// whether there was one.
    ///
    /// # Errors
    ///
    /// [`ClientError::Local`] when the record exists but cannot be removed.
    pub fn clear_stop_record(&self) -> Result<bool> {
        match &self.options.stop_file {
            Some(path) => Ok(StopRecord::clear(path)?),
            None => Ok(false),
        }
    }

    /// Starts the daemon unless it already answers, and waits until it does.
    ///
    /// # Errors
    ///
    /// [`ClientError::Stopped`] while the stop record exists; [`ClientError::Spawn`] when it
    /// cannot be started or does not become ready in time.
    pub async fn ensure_running(&self) -> Result<DaemonStart> {
        if self.health().await.is_ok() {
            return Ok(DaemonStart::AlreadyRunning);
        }
        let spawn = self
            .options
            .spawn
            .clone()
            .unwrap_or_else(SpawnOptions::beside_current_exe);
        self.start_daemon(&spawn).await?;
        Ok(DaemonStart::Started)
    }

    /// `GET /snapshot`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with status 503 before the first sample.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        self.get("/snapshot").await
    }

    /// `POST /can-fit`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with status 422 for an invalid profile.
    pub async fn can_fit(&self, request: &CanFitRequest) -> Result<Verdict> {
        let url = self.url("/can-fit");
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        decode(response).await
    }

    /// `POST /leases`. The request may stay open for `wait_timeout_secs`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with status 422 for an invalid profile.
    pub async fn acquire(&self, request: &AcquireRequest) -> Result<AcquireResponse> {
        let url = self.url("/leases");
        let timeout = self.options.request_timeout + Duration::from_secs(request.wait_timeout_secs);
        let response = self
            .execute(|http, token| {
                http.post(&url)
                    .bearer_auth(token)
                    .json(request)
                    .timeout(timeout)
            })
            .await?;
        decode(response).await
    }

    /// `POST /leases/{id}/heartbeat`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one.
    pub async fn heartbeat(&self, id: LeaseId, session: &SessionKey) -> Result<HeartbeatResponse> {
        let path = format!("/leases/{}/heartbeat?session={}", id.0, encode(&session.0));
        let url = self.url(&path);
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token))
            .await?;
        decode(response).await
    }

    /// `POST /leases/{id}/wait`: keeps waiting for a queued lease, which keeps its place. The
    /// request may stay open for `wait_timeout_secs`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one.
    pub async fn wait(
        &self,
        id: LeaseId,
        session: &SessionKey,
        wait_timeout_secs: u64,
    ) -> Result<AcquireResponse> {
        let path = format!("/leases/{}/wait?session={}", id.0, encode(&session.0));
        let url = self.url(&path);
        let request = WaitRequest { wait_timeout_secs };
        let timeout = self.options.request_timeout + Duration::from_secs(wait_timeout_secs);
        let response = self
            .execute(|http, token| {
                http.post(&url)
                    .bearer_auth(token)
                    .json(&request)
                    .timeout(timeout)
            })
            .await?;
        decode(response).await
    }

    /// `DELETE /leases/{id}`. Releasing an ended lease returns it unchanged. The release that
    /// ends a benchmark lease also carries its noise report.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one.
    pub async fn release(&self, id: LeaseId, session: &SessionKey) -> Result<ReleaseResponse> {
        let path = format!("/leases/{}?session={}", id.0, encode(&session.0));
        let url = self.url(&path);
        let response = self
            .execute(|http, token| http.delete(&url).bearer_auth(token))
            .await?;
        decode(response).await
    }

    /// `POST /leases/{id}/bind`: the command under the lease's tool call `tool_use_id` is about
    /// to run.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one, 409 when the lease is not active.
    pub async fn bind(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &BindRequest,
    ) -> Result<()> {
        let path = format!("/leases/{}/bind?session={}", id.0, encode(&session.0));
        let url = self.url(&path);
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        Ok(())
    }

    /// `POST /calls/ended`: the tool call `tool_use_id` of `session` ended.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 from a daemon that predates the route.
    pub async fn end_call(&self, request: &CallEndedRequest) -> Result<()> {
        let url = self.url("/calls/ended");
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        Ok(())
    }

    /// `POST /calls/not-started`: the command of the tool call `request.tool_use_id`, or of any
    /// call of the session without one, will never start. The daemon has no such route yet, so
    /// a caller must expect 404.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 from a daemon that predates the route.
    pub async fn call_not_started(&self, request: &CallNotStartedRequest) -> Result<()> {
        let url = self.url("/calls/not-started");
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        Ok(())
    }

    /// `POST /calls/stopped`: a turn of the session or of one subagent ended, with the
    /// background tasks still running. The daemon has no such route yet, so a caller must
    /// expect 404.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 from a daemon that predates the route.
    pub async fn calls_stopped(&self, request: &StopRequest) -> Result<()> {
        let url = self.url("/calls/stopped");
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        Ok(())
    }

    /// `POST /leases/{id}/guard`: `allot guard` is about to run a command under the lease as a
    /// child of `request.process`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 when the lease belongs to another session or
    /// holder, 404 for an unknown lease, 409 when the lease is not active, 422 when the request
    /// names neither a session nor a holder.
    pub async fn guard(&self, id: LeaseId, request: &GuardRequest) -> Result<()> {
        let url = self.url(&format!("/leases/{}/guard", id.0));
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        Ok(())
    }

    /// `POST /leases/{id}/kill`: ends an active lease of any session and terminates its bound
    /// process tree. The request may stay open while the tree is terminated.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 for an unknown lease, 409 for a queued or ended
    /// one or a refused kill, 503 before the first sample.
    pub async fn kill(&self, id: LeaseId) -> Result<KillResponse> {
        let url = self.url(&format!("/leases/{}/kill", id.0));
        let timeout = self.options.request_timeout + KILL_WAIT;
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token).timeout(timeout))
            .await?;
        decode(response).await
    }

    /// `POST /leases/{id}/remove`: ends a queued lease of any session before it starts.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 for an unknown lease, 409 for an active or ended
    /// one.
    pub async fn remove(&self, id: LeaseId) -> Result<RemoveResponse> {
        let url = self.url(&format!("/leases/{}/remove", id.0));
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token))
            .await?;
        decode(response).await
    }

    /// `POST /leases/{id}/answer`: answers a resize of an active lease, as its holder `session`
    /// or, with `None`, as the user.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one, 409 for a lease that is not running or never resized or a pin `config.toml` could
    /// not take, 422 for cores that are not more than the lease holds.
    pub async fn answer(
        &self,
        id: LeaseId,
        session: Option<&SessionKey>,
        request: &AnswerRequest,
    ) -> Result<AnswerResponse> {
        let path = match session {
            Some(session) => format!("/leases/{}/answer?session={}", id.0, encode(&session.0)),
            None => format!("/leases/{}/answer", id.0),
        };
        let url = self.url(&path);
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token).json(request))
            .await?;
        decode(response).await
    }

    /// `PATCH /settings`: writes `patch` to `config.toml` if the file still has its revision.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 409 when the file changed since its revision was read,
    /// 422 naming each rejected value.
    pub async fn change_settings(&self, patch: &SettingsPatch) -> Result<SettingsState> {
        let url = self.url("/settings");
        let response = self
            .execute(|http, token| http.patch(&url).bearer_auth(token).json(patch))
            .await?;
        decode(response).await
    }

    /// `GET /notices`: kills and removals `session` has not been told about, oldest first.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn notices(&self, session: &SessionKey) -> Result<Vec<Notice>> {
        let path = format!("/notices?session={}", encode(&session.0));
        Ok(self.get::<NoticesResponse>(&path).await?.notices)
    }

    /// `POST /notices/{id}/delivered`. Returns `false` when an earlier call already recorded
    /// the delivery.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's lease, 404 for an unknown
    /// one.
    pub async fn mark_delivered(&self, id: LeaseId, session: &SessionKey) -> Result<bool> {
        let path = format!("/notices/{}/delivered?session={}", id.0, encode(&session.0));
        let url = self.url(&path);
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token))
            .await?;
        Ok(decode::<DeliveredResponse>(response).await?.delivered)
    }

    /// `GET /session-notices`: notices of every kind `session` has not been told about,
    /// oldest first.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 404 from an allotd older than session notices.
    pub async fn session_notices(&self, session: &SessionKey) -> Result<Vec<SessionNotice>> {
        let path = format!("/session-notices?session={}", encode(&session.0));
        Ok(self.get::<SessionNoticesResponse>(&path).await?.notices)
    }

    /// `POST /session-notices/{id}/delivered`. Returns `false` when an earlier call already
    /// recorded the delivery.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with 403 for another session's notice, 404 for an unknown
    /// one.
    pub async fn mark_session_notice_delivered(
        &self,
        id: NoticeId,
        session: &SessionKey,
    ) -> Result<bool> {
        let path = format!(
            "/session-notices/{}/delivered?session={}",
            id.0,
            encode(&session.0)
        );
        let url = self.url(&path);
        let response = self
            .execute(|http, token| http.post(&url).bearer_auth(token))
            .await?;
        Ok(decode::<DeliveredResponse>(response).await?.delivered)
    }

    /// `GET /ui/state`: everything the tray flyout shows.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with status 503 before the first sample.
    pub async fn ui_state(&self) -> Result<UiState> {
        self.get("/ui/state").await
    }

    /// `GET /leases`, oldest first.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn leases(&self, query: &LeaseQuery) -> Result<Vec<Lease>> {
        let mut params = Vec::new();
        if let Some(session) = &query.session {
            params.push(format!("session={}", encode(&session.0)));
        }
        if let Some(state) = query.state {
            params.push(format!("state={}", state.as_str()));
        }
        let path = if params.is_empty() {
            "/leases".to_owned()
        } else {
            format!("/leases?{}", params.join("&"))
        };
        Ok(self.get::<LeasesResponse>(&path).await?.leases)
    }

    /// `GET /history`: one summary per job fingerprint, most recently run first.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn history(&self) -> Result<Vec<JobSummary>> {
        Ok(self.get::<HistoryResponse>("/history").await?.jobs)
    }

    /// `GET /history/runs`: runs with `fingerprint`, newest first; the daemon's default count
    /// when `limit` is `None`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn history_runs(&self, fingerprint: &str, limit: Option<u32>) -> Result<Vec<JobRun>> {
        Ok(self.history_runs_with_stats(fingerprint, limit).await?.runs)
    }

    /// `GET /history/runs`: as [`Client::history_runs`], with the fingerprint's statistics.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn history_runs_with_stats(
        &self,
        fingerprint: &str,
        limit: Option<u32>,
    ) -> Result<HistoryRunsResponse> {
        let mut path = format!("/history/runs?fingerprint={}", encode(fingerprint));
        if let Some(limit) = limit {
            path.push_str(&format!("&limit={limit}"));
        }
        self.get::<HistoryRunsResponse>(&path).await
    }

    /// `GET /sessions`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Http` with status 503 before the first sample.
    pub async fn sessions(&self) -> Result<Vec<SessionUsage>> {
        Ok(self.get::<SessionsResponse>("/sessions").await?.sessions)
    }

    /// `POST /sessions`.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`].
    pub async fn register_session(&self, holder: &Holder) -> Result<()> {
        let url = self.url("/sessions");
        let request = RegisterSessionRequest {
            holder: holder.clone(),
        };
        self.execute(|http, token| http.post(&url).bearer_auth(token).json(&request))
            .await?;
        Ok(())
    }

    /// `POST /shutdown`. Never starts the daemon.
    ///
    /// # Errors
    ///
    /// Any [`ClientError`]; `Unreachable` when it is not running.
    pub async fn shutdown(&self) -> Result<()> {
        let url = self.url("/shutdown");
        let token = self.token()?;
        let response = self.http.post(&url).bearer_auth(token).send().await;
        checked(response.map_err(|error| transport_error(&url, &error))?).await?;
        Ok(())
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.options.base_url)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = self.url(path);
        let response = self
            .execute(|http, token| http.get(&url).bearer_auth(token))
            .await?;
        decode(response).await
    }

    /// Sends the request `build` makes. When no daemon received it: fails with
    /// [`ClientError::Stopped`] while the stop record exists, else, when spawning is allowed,
    /// starts one and sends once more. When the token was refused, reads the token file again
    /// and sends once more.
    async fn execute<F>(&self, build: F) -> Result<Response>
    where
        F: Fn(&reqwest::Client, &str) -> RequestBuilder,
    {
        match self.attempt(&build).await {
            Err(error) if error.is_unsent() => match (self.stop_record(), &self.options.spawn) {
                (Some(record), _) => Err(ClientError::Stopped(record)),
                (None, Some(spawn)) => {
                    self.start_daemon(spawn).await?;
                    self.attempt(&build).await
                }
                (None, None) => Err(error),
            },
            // The daemon writes a new token when its token file was deleted, and a long-lived
            // client still holds the old one.
            Err(error)
                if error.status() == Some(401)
                    && matches!(self.options.token, TokenSource::File(_)) =>
            {
                self.forget_token();
                self.attempt(&build).await
            }
            other => other,
        }
    }

    async fn attempt<F>(&self, build: &F) -> Result<Response>
    where
        F: Fn(&reqwest::Client, &str) -> RequestBuilder,
    {
        let token = self.token()?;
        let response = build(&self.http, &token)
            .send()
            .await
            .map_err(|error| transport_error(&self.options.base_url, &error))?;
        checked(response).await
    }

    fn token(&self) -> Result<String> {
        let path = match &self.options.token {
            TokenSource::Fixed(token) => return Ok(token.clone()),
            TokenSource::File(path) => path,
        };
        let mut cached = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(token) = cached.as_ref() {
            return Ok(token.clone());
        }
        let token = std::fs::read_to_string(path)
            .map(|token| token.trim().to_owned())
            .ok()
            .filter(|token| !token.is_empty())
            .ok_or_else(|| ClientError::NoToken(path.clone()))?;
        *cached = Some(token.clone());
        Ok(token)
    }

    fn forget_token(&self) {
        if matches!(self.options.token, TokenSource::File(_)) {
            *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    async fn start_daemon(&self, spawn: &SpawnOptions) -> Result<()> {
        if let Some(record) = self.stop_record() {
            return Err(ClientError::Stopped(record));
        }
        if spawn::in_claude_sandbox() {
            return Err(ClientError::Sandboxed);
        }
        spawn.spawn_detached().map_err(|error| {
            ClientError::Spawn(format!("{}: {error}", spawn.daemon_exe.display()))
        })?;
        let deadline = Instant::now() + spawn.ready_timeout;
        while Instant::now() < deadline {
            if self.health().await.is_ok() {
                // A first start writes a new token file.
                self.forget_token();
                return Ok(());
            }
            tokio::time::sleep(READY_POLL).await;
        }
        Err(ClientError::Spawn(format!(
            "{} started but did not answer within {} s; see {DAEMON_LOG_TEXT}",
            spawn.daemon_exe.display(),
            spawn.ready_timeout.as_secs()
        )))
    }
}

/// [`ClientError::Unreachable`] when no connection was made, else
/// [`ClientError::Interrupted`], since the daemon may have received the request.
fn transport_error(url: &str, error: &reqwest::Error) -> ClientError {
    let url = url.to_owned();
    let reason = error.to_string();
    if error.is_connect() {
        ClientError::Unreachable { url, reason }
    } else {
        ClientError::Interrupted { url, reason }
    }
}

/// Turns an error status into [`ClientError::Http`] with the body as message.
async fn checked(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let message = response.text().await.unwrap_or_default();
    Err(ClientError::Http {
        status: status.as_u16(),
        message,
    })
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
    response
        .json()
        .await
        .map_err(|error| ClientError::Decode(error.to_string()))
}

/// Percent-encodes a query value; letters, digits, and `-._~` pass unchanged.
fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(encode("3f2a-9c1e_x.y~z"), "3f2a-9c1e_x.y~z");
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}
