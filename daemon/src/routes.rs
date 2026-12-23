//! HTTP routes. Every route except `/health` requires the bearer token.

use std::time::{Duration, Instant};

use allot_core::{
    admission::Room,
    history::{self, ESTIMATE_RUNS, Estimate, Lowering},
    kill::{KillPlan, KillRefusal, KillReport, Protected, SpareReason},
    ledger::{Ledger, LedgerError, Transition},
    meter::MeteredRun,
};
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, BindRequest, CanFitRequest, DeliveredResponse,
        GuardRequest, HealthResponse, HeartbeatResponse, HistoryResponse, HistoryRunsQuery,
        HistoryRunsResponse, KillResponse, KilledProcess, LeaseOwner, LeaseQuery, LeasesResponse,
        NextReservation, NoticesResponse, ProfileSpec, RegisterSessionRequest, ReleaseResponse,
        RemoveResponse, RunReport, SessionNoticesResponse, SessionsResponse, ShutdownRequest,
        UnkilledProcess, Verdict, WaitRequest,
    },
    config::{Config, ResizePin, Sizing},
    stop::StopRecord,
    types::{
        EndCause, JobClass, JobProfile, JobRun, Lease, LeaseBinding, LeaseId, LeaseKind,
        LeaseState, NoticeId, ResizeHold, SessionKey, Snapshot,
    },
    ui::UiState,
};
use anyhow::anyhow;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, Request, State},
    http::{
        StatusCode,
        header::{AUTHORIZATION, HOST},
    },
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, post},
};
use tokio::sync::watch;

use crate::{
    answers,
    automatic::{self, HookWait},
    db::repo::{self, LeaseDraft},
    error::AppError,
    scopes, settings,
    state::{AppState, Latest, Requested, Shared, now_ms},
    ui, updates,
};

// Longer waits risk client and proxy timeouts; the caller can heartbeat and ask again.
const MAX_ACQUIRE_WAIT: Duration = Duration::from_secs(120);

// Overlapped runs are skipped, so an estimate, and the statistics beside it, read more rows than
// they use.
pub(crate) const ESTIMATE_SCAN: u32 = ESTIMATE_RUNS as u32 * 5;

// Rows the history summary groups; the default retention cap keeps the table at or below it.
const SUMMARY_SCAN: u32 = 5_000;

const DEFAULT_HISTORY_RUNS: u32 = 20;
const MAX_HISTORY_RUNS: u32 = 500;

/// The longest lease label and logged command line kept. A label goes back to every panel on
/// every poll, so a command pasted whole, such as a long heredoc, is cut here.
const MAX_LABEL_CHARS: usize = 512;
/// The longest working directory kept; longer than any real path.
const MAX_CWD_CHARS: usize = 4_096;

/// Whether a working directory a lease named can be opened as a folder: it is not empty and
/// [`clipped`] did not cut it, which leaves exactly `MAX_CWD_CHARS` characters ending in an
/// ellipsis.
pub(crate) fn cwd_openable(cwd: &str) -> bool {
    !cwd.is_empty() && !(cwd.ends_with('\u{2026}') && cwd.chars().count() == MAX_CWD_CHARS)
}

/// `text` cut to `max_chars` characters, the last one an ellipsis, when it is longer.
fn clipped(mut text: String, max_chars: usize) -> String {
    if let Some((cut, _)) = text.char_indices().nth(max_chars.saturating_sub(1))
        && text.chars().count() > max_chars
    {
        text.truncate(cut);
        text.push('\u{2026}');
    }
    text
}

/// Every route, with the token check on all but `/health`.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/snapshot", get(snapshot))
        .route("/can-fit", post(can_fit))
        .route("/leases", get(list_leases).post(acquire))
        .route("/leases/{id}", delete(release))
        .route("/leases/{id}/heartbeat", post(heartbeat))
        .route("/leases/{id}/wait", post(wait))
        .route("/leases/{id}/bind", post(bind))
        .route("/calls/ended", post(automatic::call_ended))
        .route("/calls/not-started", post(automatic::call_not_started))
        .route("/calls/stopped", post(automatic::calls_stopped))
        .route("/leases/{id}/guard", post(guard))
        .route("/leases/{id}/kill", post(kill))
        .route("/leases/{id}/remove", post(remove))
        .route("/leases/{id}/answer", post(answers::answer))
        .route("/notices", get(notices))
        .route("/notices/{id}/delivered", post(notice_delivered))
        .route("/session-notices", get(session_notices))
        .route(
            "/session-notices/{id}/delivered",
            post(session_notice_delivered),
        )
        .route("/ui/state", get(ui_state))
        .route("/sessions", get(sessions).post(register_session))
        .route("/history", get(job_history))
        .route("/history/runs", get(history_runs))
        .route("/shutdown", post(shutdown))
        .route("/update/check", post(updates::check_now))
        .route("/update/start", post(updates::start_update))
        .route("/update/announced", post(updates::announced))
        .route("/settings", get(settings::read).patch(settings::change))
        .route("/settings/preview", post(settings::preview))
        .route("/classify", post(settings::classify))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_token))
        .route("/health", get(health))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_local_host,
        ))
        .with_state(state)
}

async fn require_token(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let presented = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let accepted = presented.is_some_and(|presented| {
        same_secret(presented, &state.token())
            || (state.reread_token() && same_secret(presented, &state.token()))
    });
    if !accepted {
        return Err(AppError::Unauthorized);
    }
    Ok(next.run(request).await)
}

/// Refuses a request whose `Host` names anything but this allotd on the loopback address: a web
/// page that rebinds its own name to 127.0.0.1 sends its name, and every client of allotd dials
/// `127.0.0.1:<port>`. A request without a `Host` comes from no browser and passes.
async fn require_local_host(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let host = request.headers().get(HOST).map(|value| value.to_str());
    if let Some(host) = host
        && !host.is_ok_and(|host| is_local_host(host, state.listening_port))
    {
        return Err(AppError::Forbidden(
            "allotd answers only requests addressed to 127.0.0.1 or localhost".to_owned(),
        ));
    }
    Ok(next.run(request).await)
}

fn is_local_host(host: &str, port: u16) -> bool {
    host.rsplit_once(':').is_some_and(|(name, given)| {
        (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")) && given.parse() == Ok(port)
    })
}

/// Compares in time that depends only on the lengths, so a local process timing the answers
/// learns nothing about the token's bytes.
fn same_secret(presented: &str, token: &str) -> bool {
    let (presented, token) = (presented.as_bytes(), token.as_bytes());
    presented.len() == token.len()
        && presented
            .iter()
            .zip(token)
            .fold(0_u8, |differs, (a, b)| differs | (a ^ b))
            == 0
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    let mut health = health_of(&state);
    // Anything on the machine can read `/health`, a web page included, so its config error
    // names the file without the folder, which holds the user's name. The routes behind the
    // token keep the whole path.
    if let Some(path) = &state.config_path {
        health.config_error = health
            .config_error
            .map(|error| without_folder(&error, path));
    }
    Json(health)
}

/// `error` with the full `path` it starts with cut to the file's name.
fn without_folder(error: &str, path: &std::path::Path) -> String {
    let full = path.display().to_string();
    match (error.strip_prefix(&full), path.file_name()) {
        (Some(rest), Some(name)) => format!("{}{rest}", name.to_string_lossy()),
        _ => error.to_owned(),
    }
}

pub(crate) fn health_of(state: &Shared) -> HealthResponse {
    HealthResponse {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
        uptime_secs: state.started.elapsed().as_secs(),
        config_error: state.config_error(),
    }
}

async fn ui_state(State(state): State<AppState>) -> Result<Json<UiState>, AppError> {
    let service = health_of(&state);
    Ok(Json(ui::ui_state(&state, service).await?))
}

/// Stops the daemon gracefully after this response; Windows has no signal another process
/// can send a detached daemon. With a [`ShutdownRequest`] body the stop record is written
/// first, so no session starts allotd again; when it cannot be written, allotd keeps running,
/// since a stop that does not last would only confuse.
async fn shutdown(State(state): State<AppState>, body: Bytes) -> Result<StatusCode, AppError> {
    let request = if body.is_empty() {
        None
    } else {
        let Json(request) = Json::<ShutdownRequest>::from_bytes(&body).map_err(|rejection| {
            AppError::Validation(format!("not a shutdown request: {}", rejection.body_text()))
        })?;
        Some(request)
    };
    stop(&state, request, "HTTP").await?;
    Ok(StatusCode::ACCEPTED)
}

/// Stops the daemon gracefully, first writing the stop record when `request` says who
/// stopped it. `over` names the transport for the log.
pub(crate) async fn stop(
    state: &Shared,
    request: Option<ShutdownRequest>,
    over: &str,
) -> Result<(), AppError> {
    if let Some(request) = request {
        record_stop(state, request).await?;
    }
    tracing::info!("shutdown requested over {over}");
    state.shutdown.send_replace(true);
    Ok(())
}

async fn record_stop(state: &Shared, request: ShutdownRequest) -> Result<(), AppError> {
    let path = state
        .stop_file
        .clone()
        .ok_or_else(|| anyhow!("this allotd has no stop record file"))?;
    let record = StopRecord::now(request.by);
    tokio::task::spawn_blocking(move || record.write(&path))
        .await
        .map_err(|error| anyhow!("writing the stop record: {error}"))?
        .map_err(|error| anyhow!("writing the stop record: {error}"))?;
    tracing::info!("stop record written: stopped {}", request.by.how());
    Ok(())
}

async fn snapshot(State(state): State<AppState>) -> Result<Json<Snapshot>, AppError> {
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    Ok(Json(latest.snapshot.clone()))
}

async fn sessions(State(state): State<AppState>) -> Result<Json<SessionsResponse>, AppError> {
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    Ok(Json(SessionsResponse {
        sessions: latest.snapshot.sessions.clone(),
    }))
}

async fn register_session(
    State(state): State<AppState>,
    Json(request): Json<RegisterSessionRequest>,
) -> StatusCode {
    let holder = &request.holder;
    // The holder's PID and start time decide whether its leases live, so a session whose
    // leases expire at once can be checked against the process table.
    tracing::info!(
        session = %holder.session.0,
        pid = holder.pid,
        start_time = holder.pid_start_time,
        "session registered"
    );
    state.connect(request.holder).await;
    StatusCode::NO_CONTENT
}

async fn can_fit(
    State(state): State<AppState>,
    Json(request): Json<CanFitRequest>,
) -> Result<Json<Verdict>, AppError> {
    let resolved = resolve_profile(
        &state.settings().config,
        &request.profile,
        request.min_cores,
        request.min_ram_mb,
    )?;
    let declared = resolved.profile;
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    let estimate = match &request.label {
        Some(label) => {
            let cwd = request.cwd.as_deref().unwrap_or_default();
            let lowering = Lowering::for_request(
                &state.settings().config.estimates,
                request.kind,
                request.min_cores,
                request.min_ram_mb,
            );
            estimate(&state, declared, label, cwd, request.kind, lowering)
                .await?
                .0
        }
        None => Estimate {
            profile: declared,
            reasons: Vec::new(),
        },
    };
    let ledger = state.ledger.lock().await;
    let mut verdict = ledger.can_fit(
        &estimate.profile,
        Some(resolved.min_cores),
        resolved.min_ram_mb,
        request.kind,
        &latest.snapshot,
        now_ms(),
    );
    verdict.reasons.splice(0..0, estimate.reasons);
    Ok(Json(verdict))
}

/// The fewest cores a request may start with once history changed its cores: its resolved
/// minimum, but never above the cores it now asks for. A class or preset's default minimum
/// does not bound lowering, so a lowered request may ask for fewer cores than that default.
fn start_minimum(min_cores: f32, estimated: &JobProfile) -> f32 {
    min_cores.min(estimated.cores)
}

/// [`start_minimum`] for a RAM minimum, which stays unset when nothing named one.
fn start_minimum_ram(min_ram_mb: Option<u64>, estimated: &JobProfile) -> Option<u64> {
    min_ram_mb.map(|min_ram_mb| min_ram_mb.min(estimated.ram_mb))
}

/// `declared` changed by what similar past runs of `label` in `cwd` used: raised, and lowered
/// as far as `lowering` allows. Before the first sample there is no ceiling to cap at, so
/// history is left out. A normal request whose job is pinned reserves the pinned cores and RAM in
/// place of history's, up to the ceiling, and comes with [`ResizeHold::Pinned`] for its lease.
async fn estimate(
    state: &AppState,
    declared: JobProfile,
    label: &str,
    cwd: &str,
    kind: LeaseKind,
    lowering: Option<Lowering>,
) -> Result<(Estimate, Option<ResizeHold>), AppError> {
    let settings = state.settings();
    let fingerprint = history::fingerprint(&settings.classifier, label, cwd);
    let pin = (kind == LeaseKind::Normal)
        .then(|| settings.config.resize.pin_of(&fingerprint))
        .flatten();
    let mut estimate = Estimate {
        profile: declared,
        reasons: Vec::new(),
    };
    let Some(latest) = state.latest() else {
        return Ok(pinned(estimate, pin, None));
    };
    let runs = state
        .with_db(move |conn| repo::recent_job_runs(conn, &fingerprint, ESTIMATE_SCAN))
        .await?;
    let ceiling = state.ledger.lock().await.ceiling(&latest.snapshot);
    if let Some(learned) = history::learned(&runs) {
        estimate = history::estimate(&declared, Some(&learned), &ceiling, lowering.as_ref());
    }
    Ok(pinned(estimate, pin, Some(&ceiling)))
}

/// `estimate` with its cores, and its RAM when the pin names it, set to those of `pin`, each
/// capped at `ceiling`, and the hold its lease starts with.
fn pinned(
    mut estimate: Estimate,
    pin: Option<&ResizePin>,
    ceiling: Option<&Room>,
) -> (Estimate, Option<ResizeHold>) {
    let Some(pin) = pin else {
        return (estimate, None);
    };
    // A ceiling is a sum of whole and fractional cores of this machine, well inside f32.
    estimate.profile.cores = ceiling.map_or(pin.cores, |ceiling| {
        pin.cores.min(ceiling.cores.max(0.0) as f32)
    });
    let mut reason = format!("this job is pinned to {} cores", pin.cores);
    if let Some(ram_mb) = pin.ram_mb {
        // The cast drops the fraction and takes a negative room as 0.
        estimate.profile.ram_mb =
            ceiling.map_or(ram_mb, |ceiling| ram_mb.min(ceiling.ram_mb as u64));
        reason.push_str(&format!(" and {ram_mb} MB RAM"));
    }
    estimate.reasons.push(reason);
    (estimate, Some(ResizeHold::Pinned))
}

async fn job_history(State(state): State<AppState>) -> Result<Json<HistoryResponse>, AppError> {
    let runs = state
        .with_db(|conn| repo::latest_job_runs(conn, SUMMARY_SCAN))
        .await?;
    Ok(Json(HistoryResponse {
        jobs: history::summarize(&runs),
    }))
}

async fn history_runs(
    State(state): State<AppState>,
    Query(query): Query<HistoryRunsQuery>,
) -> Result<Json<HistoryRunsResponse>, AppError> {
    let limit = query
        .limit
        .unwrap_or(DEFAULT_HISTORY_RUNS)
        .min(MAX_HISTORY_RUNS);
    // The statistics read as many runs as an estimate, which may be more than the caller asked
    // to see.
    let mut runs = state
        .with_db(move |conn| {
            repo::recent_job_runs(conn, &query.fingerprint, limit.max(ESTIMATE_SCAN))
        })
        .await?;
    let stats = history::stats(&runs);
    runs.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(Json(HistoryRunsResponse { runs, stats }))
}

async fn list_leases(
    State(state): State<AppState>,
    Query(query): Query<LeaseQuery>,
) -> Result<Json<LeasesResponse>, AppError> {
    let leases = state
        .with_db(move |conn| repo::list_leases(conn, &query))
        .await?;
    Ok(Json(LeasesResponse { leases }))
}

async fn acquire(
    State(state): State<AppState>,
    Json(mut request): Json<AcquireRequest>,
) -> Result<Json<AcquireResponse>, AppError> {
    automatic::check_request(&request)?;
    let resolved = resolve_profile(
        &state.settings().config,
        &request.profile,
        request.min_cores,
        request.min_ram_mb,
    )?;
    // Cut before the history lookup, so past runs are matched by the label that is stored.
    request.label = clipped(request.label, MAX_LABEL_CHARS);
    let cwd = clipped(request.cwd.unwrap_or_default(), MAX_CWD_CHARS);
    let lowering = Lowering::for_request(
        &state.settings().config.estimates,
        request.kind,
        request.min_cores,
        request.min_ram_mb,
    );
    let (estimate, resize_hold) = estimate(
        &state,
        resolved.profile,
        &request.label,
        &cwd,
        request.kind,
        lowering,
    )
    .await?;
    // History only raises cores up to the ceiling, never below the declared cores, so fewer
    // cores here means they were lowered.
    let declared_cores =
        (estimate.profile.cores < resolved.profile.cores).then_some(resolved.profile.cores);
    // A benchmark keeps its full request, so its measurements stay comparable.
    let min_cores = match request.kind {
        LeaseKind::BenchmarkExclusive => estimate.profile.cores,
        _ => start_minimum(resolved.min_cores, &estimate.profile),
    };
    // Nobody can tell Claude in time to narrow the command of an automatic lease, so its RAM is
    // never cut, whatever its class allows.
    let min_ram_mb = match request.kind {
        LeaseKind::BenchmarkExclusive => None,
        _ if request.automatic.is_some() => None,
        _ => start_minimum_ram(resolved.min_ram_mb, &estimate.profile),
    };
    state.connect(request.holder.clone()).await;
    let session = request.holder.session.clone();
    let now = now_ms();
    let ttl_ms = i64::try_from(state.heartbeat_ttl().as_millis()).unwrap_or(i64::MAX);
    let draft = LeaseDraft {
        holder: request.holder,
        kind: request.kind,
        class: resolved.class,
        profile: estimate.profile,
        min_cores,
        min_ram_mb,
        declared_cores,
        label: request.label,
        cwd,
        requested_at_ms: now,
        expires_at_ms: now.saturating_add(ttl_ms),
        resize_hold,
        automatic: request.automatic,
    };

    let changes = state.changes.subscribe();
    let lease = state
        .with_db(move |conn| repo::insert_lease(conn, &draft))
        .await?;
    let id = lease.id;
    let hook = lease.automatic.is_some().then(|| HookWait::new(&state, id));
    let requested = Requested {
        declared: resolved.profile,
        lowering,
    };
    {
        let mut ledger = state.ledger.lock().await;
        ledger.enqueue(lease)?;
        state.remember_request(id, requested, ledger.leases());
        // A queued lease is news to the panels even when the tick grants nothing.
        state.notify_changes();
        state.tick(&mut ledger).await?;
    }
    let Json(mut response) =
        wait_for_grant(&state, id, &session, request.wait_timeout_secs, changes).await?;
    if let Some(hook) = hook {
        response = hook.answer(response).await?;
    }
    response.verdict.reasons.splice(0..0, estimate.reasons);
    Ok(Json(response))
}

/// Keeps waiting for a queued lease, which keeps its place. Answers at once for a lease
/// that is already active or has ended.
async fn wait(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
    Json(request): Json<WaitRequest>,
) -> Result<Json<AcquireResponse>, AppError> {
    let id = LeaseId(id);
    let changes = state.changes.subscribe();
    stored_lease(&state, id, &owner.session).await?;
    wait_for_grant(
        &state,
        id,
        &owner.session,
        request.wait_timeout_secs,
        changes,
    )
    .await
}

/// Holds the request open until lease `id` stops being queued or `wait_timeout_secs` pass,
/// then answers with the lease and why it runs or waits.
async fn wait_for_grant(
    state: &AppState,
    id: LeaseId,
    session: &SessionKey,
    wait_timeout_secs: u64,
    mut changes: watch::Receiver<u64>,
) -> Result<Json<AcquireResponse>, AppError> {
    let wait = Duration::from_secs(wait_timeout_secs).min(MAX_ACQUIRE_WAIT);
    let deadline = Instant::now() + wait;
    // The client can only heartbeat the lease once this response names it, and the open
    // request already proves the holder is alive, so the wait keeps the lease from expiring.
    let renew_every = state.heartbeat_ttl() / 3;
    let mut renew_at = Instant::now() + renew_every;
    let mut stopping = state.shutdown.subscribe();
    while is_queued(state, id).await {
        let now = Instant::now();
        if now >= deadline || *stopping.borrow() {
            break;
        }
        if now >= renew_at {
            renew(state, id, session).await?;
            renew_at = now + renew_every;
        }
        let wake = deadline.min(renew_at).saturating_duration_since(now);
        tokio::select! {
            changed = tokio::time::timeout(wake, changes.changed()) => {
                if let Ok(Err(_)) = changed {
                    break;
                }
            }
            _ = stopping.wait_for(|stop| *stop) => break,
        }
    }
    // A full TTL from the response gives the client time to start heartbeating.
    renew(state, id, session).await?;

    let lease = state
        .with_db(move |conn| repo::get_lease(conn, id))
        .await?
        .ok_or_else(|| anyhow!("lease {} vanished from the database", id.0))?;
    let mut verdict = lease_verdict(state, &lease).await;
    if lease.state == LeaseState::Queued && *stopping.borrow() {
        verdict.reasons.push(format!(
            "allotd is restarting; the lease keeps its place, so resume it with lease_id {} once \
             allotd is back",
            id.0
        ));
    }
    Ok(Json(AcquireResponse { lease, verdict }))
}

async fn heartbeat(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<HeartbeatResponse>, AppError> {
    let id = LeaseId(id);
    let (lease_state, expires_at_ms, end_cause) = match renew(&state, id, &owner.session).await? {
        Some((lease_state, expires_at_ms)) => (lease_state, expires_at_ms, None),
        None => {
            let lease = stored_lease(&state, id, &owner.session).await?;
            (lease.state, lease.expires_at_ms, lease.end_cause)
        }
    };
    Ok(Json(HeartbeatResponse {
        state: lease_state,
        expires_at_ms,
        end_cause,
    }))
}

/// Moves a tracked lease's deadline one TTL from now, in the ledger and the database, and
/// returns its state and new deadline. `None` when the ledger no longer tracks the lease.
async fn renew(
    state: &AppState,
    id: LeaseId,
    session: &SessionKey,
) -> Result<Option<(LeaseState, i64)>, AppError> {
    let mut ledger = state.ledger.lock().await;
    let (lease_state, expires_at_ms) = match ledger.heartbeat(id, session, now_ms()) {
        Ok(lease) => (lease.state, lease.expires_at_ms),
        Err(LedgerError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    state
        .with_db(move |conn| repo::renew_lease(conn, id, expires_at_ms))
        .await?;
    Ok(Some((lease_state, expires_at_ms)))
}

async fn release(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<ReleaseResponse>, AppError> {
    let id = LeaseId(id);
    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    let mut ended_before = false;
    let finished = match ledger.release(id, &owner.session, now) {
        Ok(released) => {
            let transition = Transition {
                id,
                to: LeaseState::Released,
                reason: "released by holder".to_owned(),
                shrunk_to: None,
                call: None,
            };
            state.persist(&[transition], now).await?;
            state.notify_changes();
            // The freed room may let queued leases start right away.
            state.tick(&mut ledger).await?;
            released
                .run
                .map(|run| job_run(&state, &released.lease, &run, EndCause::Released, now))
        }
        Err(LedgerError::NotFound(_)) => {
            ended_before = true;
            None
        }
        Err(error) => return Err(error.into()),
    };
    drop(ledger);

    let requested = state.take_request(id);
    let noise = finished.as_ref().and_then(|job| job.noise);
    let run = finished.as_ref().map(|job| RunReport {
        used: history::used(job),
        counted: history::counts(job),
    });
    if let Some(job) = finished {
        store_job_run(&state, job).await;
    }
    let lease = stored_lease(&state, id, &owner.session).await?;
    let already_ended = ended_before && lease.automatic.is_some();
    let next = match requested.filter(|_| run.is_some()) {
        Some(requested) => next_reservation(&state, &lease, requested).await,
        None => None,
    };
    Ok(Json(ReleaseResponse {
        lease,
        noise,
        run,
        next,
        already_ended,
    }))
}

/// What `lease`'s request would reserve if made again now, its run included: the estimate
/// acquire makes. The lease already ended, so a failed read is logged, not returned.
async fn next_reservation(
    state: &AppState,
    lease: &Lease,
    requested: Requested,
) -> Option<NextReservation> {
    match estimate(
        state,
        requested.declared,
        &lease.label,
        &lease.cwd,
        lease.kind,
        requested.lowering,
    )
    .await
    {
        Ok((estimate, _)) => Some(NextReservation {
            profile: estimate.profile,
            reasons: estimate.reasons,
        }),
        Err(error) => {
            tracing::error!(
                lease = lease.id.0,
                "estimating the next run failed: {error}"
            );
            None
        }
    }
}

/// Records that the PreToolUse hook let a command run under an active lease, beside the other
/// commands bound to it. The command's process tree is found on later samples. An automatic
/// lease whose hook stopped waiting becomes this call's.
async fn bind(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
    Json(request): Json<BindRequest>,
) -> Result<StatusCode, AppError> {
    if request.tool_use_id.trim().is_empty() {
        return Err(AppError::Validation(
            "tool_use_id must not be empty".to_owned(),
        ));
    }
    let id = LeaseId(id);
    let binding = LeaseBinding::of_call(request.tool_use_id, now_ms());
    let tool_use_id = binding.tool_use_id.clone();
    let mut ledger = state.ledger.lock().await;
    let lease = match ledger.bind(id, &owner.session, binding) {
        Ok(lease) => lease.clone(),
        Err(LedgerError::NotFound(_)) => {
            drop(ledger);
            stored_lease(&state, id, &owner.session).await?;
            return Err(untracked(&state, id).await);
        }
        Err(error) => return Err(error.into()),
    };
    // Written under the ledger lock, so a sample's rebind cannot overwrite a newer report.
    automatic::store_call(&state, &lease).await?;
    drop(ledger);
    // The scope takes the first shell that starts, which may be another command's. Such a guess
    // must not decide what an automatic lease measures and kills.
    if lease.automatic.is_none() {
        let granted_at_ms = lease.granted_at_ms.unwrap_or(lease.requested_at_ms);
        scopes::follow_command(&state, id, granted_at_ms, &lease.holder, lease.profile);
    }
    let command = clipped(request.command.unwrap_or_default(), MAX_LABEL_CHARS);
    tracing::info!(lease = id.0, tool_use_id, command, "command reported");
    Ok(StatusCode::NO_CONTENT)
}

/// Records that `allot guard` is about to run a command under an active lease as a child of
/// its own process, which stays the command's root while it runs. The guard names its session,
/// its holder's PID, or both, and either one that differs from the lease's holder refuses it.
async fn guard(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<GuardRequest>,
) -> Result<StatusCode, AppError> {
    if request.session.is_none() && request.holder_pid.is_none() {
        return Err(AppError::Validation(
            "a guard names its session, its holder's PID, or both".to_owned(),
        ));
    }
    let id = LeaseId(id);
    let mut ledger = state.ledger.lock().await;
    let Some(holder) = tracked(&ledger, id).map(|lease| lease.holder.clone()) else {
        drop(ledger);
        return Err(untracked(&state, id).await);
    };
    let other_session = request
        .session
        .as_ref()
        .is_some_and(|session| session != &holder.session);
    let other_holder = request.holder_pid.is_some_and(|pid| pid != holder.pid);
    if other_session || other_holder {
        return Err(AppError::Forbidden(format!(
            "lease {} is held by another Claude session",
            id.0
        )));
    }
    let binding = LeaseBinding::guard(request.process, now_ms());
    let bindings = ledger.bind(id, &holder.session, binding)?.bindings.clone();
    // A guarded command is not moved into the lease's scope, and allotd cannot tell whether it
    // started there. A Windows lease job holds it, or the holder's gap shows that none does.
    if cfg!(unix) {
        state.memory.doubt(id);
    }
    // Written under the ledger lock, so a sample's rebind cannot overwrite a newer report.
    state
        .with_db(move |conn| repo::set_bindings(conn, id, &bindings))
        .await?;
    drop(ledger);
    let command = clipped(request.command.unwrap_or_default(), MAX_LABEL_CHARS);
    tracing::info!(
        lease = id.0,
        pid = request.process.pid,
        command,
        "guarded command reported"
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Ends an active lease as killed, whichever session holds it, then terminates its bound
/// process tree. The lease ends first, so the hook that sees the command fail already finds
/// the notice. A lease without a running bound tree ends anyway, with nothing terminated.
pub(crate) async fn kill(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<KillResponse>, AppError> {
    let id = LeaseId(id);
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    let Some(lease) = tracked(&ledger, id).cloned() else {
        drop(ledger);
        return Err(untracked(&state, id).await);
    };
    if lease.state != LeaseState::Active {
        return Err(AppError::Conflict(format!(
            "lease {} is queued; remove it instead",
            id.0
        )));
    }
    let plans = match plan_kills(&lease, &ledger, &latest) {
        Ok(plans) => Ok(plans),
        Err(refusal @ (KillRefusal::NotBound | KillRefusal::RootGone { .. })) => {
            Err(refusal.to_string())
        }
        Err(refusal) => {
            return Err(AppError::Conflict(format!(
                "lease {} was not killed: {refusal}",
                id.0
            )));
        }
    };

    let released = ledger.end(id, EndCause::Killed, now)?;
    // Read while the lease's processes and scope are still there.
    let finished = released
        .run
        .as_ref()
        .map(|run| job_run(&state, &released.lease, run, EndCause::Killed, now));
    state
        .with_db(move |conn| repo::end_lease(conn, id, EndCause::Killed, now, "killed by the user"))
        .await?;
    // Under the ledger lock, so a sample cannot release the scope before it is killed.
    let scoped = state.scopes.kill(id).await.unwrap_or_default();
    state.notify_changes();
    // The freed room may let queued leases start right away.
    state.tick(&mut ledger).await?;
    drop(ledger);
    if let Some(job) = finished {
        store_job_run(&state, job).await;
    }

    let (report, untouched_reason) = match plans {
        Ok(plans) => (kill_trees(plans).await?, None),
        Err(reason) => (KillReport::default(), Some(reason)),
    };
    // The scope's processes already ended; the tree kill caught what never moved into it.
    let in_scope = |pid: u32| scoped.iter().any(|(scoped_pid, _)| *scoped_pid == pid);
    let untouched_reason = untouched_reason.filter(|_| scoped.is_empty());
    tracing::info!(
        lease = id.0,
        scoped = scoped.len(),
        terminated = report.terminated.len(),
        failed = report.failed.len(),
        spared = report.spared.len(),
        untouched = untouched_reason.as_deref().unwrap_or_default(),
        "lease killed by the user"
    );
    let lease = ended_lease(&state, id).await?;
    Ok(Json(KillResponse {
        lease,
        terminated: scoped
            .iter()
            .map(|(pid, name)| KilledProcess {
                pid: *pid,
                name: name.clone(),
            })
            .chain(
                report
                    .terminated
                    .iter()
                    .filter(|target| !in_scope(target.pid))
                    .map(|target| KilledProcess {
                        pid: target.pid,
                        name: target.name.clone(),
                    }),
            )
            .collect(),
        failed: report
            .failed
            .iter()
            .filter(|failure| !in_scope(failure.target.pid))
            .map(|failure| UnkilledProcess {
                pid: failure.target.pid,
                name: failure.target.name.clone(),
                reason: failure.error.clone(),
            })
            .collect(),
        spared: report
            .spared
            .iter()
            .map(|spared| UnkilledProcess {
                pid: spared.pid,
                name: spared.name.clone(),
                reason: spare_reason(spared.reason).to_owned(),
            })
            .collect(),
        untouched_reason,
    }))
}

/// The kills of the trees bound to `lease` as the latest sample shows them, and of what its
/// commands moved out of their trees, sparing every session the daemon knows of and the daemon
/// itself. A tree the plan refuses is left alone;
/// the refusal is returned only when no tree can be killed, a hard one before one that only
/// says no tree runs.
fn plan_kills(
    lease: &Lease,
    ledger: &Ledger,
    latest: &Latest,
) -> Result<Vec<KillPlan>, KillRefusal> {
    let others = ledger
        .leases()
        .iter()
        .map(|other| &other.holder)
        .chain(latest.snapshot.sessions.iter().map(|usage| &usage.holder));
    let protected = Protected::new(&latest.processes, &lease.holder, others, std::process::id());
    let mut plans = Vec::new();
    let mut hard = None;
    let mut soft = KillRefusal::NotBound;
    // What left the tree is told from other commands by time alone, which is not enough while
    // an automatic lease shares its session: nothing says which of them started it.
    let is_guess = lease.automatic.is_some()
        && ledger.leases().iter().any(|other| {
            other.id != lease.id
                && other.state == LeaseState::Active
                && other.holder.session == lease.holder.session
        });
    if !is_guess {
        let detached =
            KillPlan::detached(lease, ledger.leases(), &latest.processes, protected.clone());
        plans.extend(detached);
    }
    for binding in &lease.bindings {
        match KillPlan::new(binding, &latest.processes, protected.clone()) {
            Ok(plan) => plans.push(plan),
            Err(refusal @ (KillRefusal::NotBound | KillRefusal::RootGone { .. })) => {
                soft = refusal;
            }
            Err(refusal) => {
                hard.get_or_insert(refusal);
            }
        }
    }
    match (plans.is_empty(), hard) {
        (false, _) => Ok(plans),
        (true, Some(refusal)) => Err(refusal),
        (true, None) => Err(soft),
    }
}

/// Runs every plan at once, so their grace periods overlap, and adds up what they did.
async fn kill_trees(plans: Vec<KillPlan>) -> anyhow::Result<KillReport> {
    let kills: Vec<_> = plans
        .into_iter()
        .map(|mut plan| tokio::task::spawn_blocking(move || allot_sampler::kill_tree(&mut plan)))
        .collect();
    let mut report = KillReport::default();
    for kill in kills {
        let done = kill
            .await
            .map_err(|error| anyhow!("the kill task failed: {error}"))?;
        report.absorb(done);
    }
    Ok(report)
}

fn spare_reason(reason: SpareReason) -> &'static str {
    match reason {
        SpareReason::Protected => "protected",
        SpareReason::OlderThanReport => "started before the command was reported",
        _ => "left running",
    }
}

/// Ends a queued lease as removed, whichever session holds it. Open acquire and wait requests
/// on it answer at once.
pub(crate) async fn remove(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<RemoveResponse>, AppError> {
    let id = LeaseId(id);
    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    let Some(lease_state) = tracked(&ledger, id).map(|lease| lease.state) else {
        drop(ledger);
        return Err(untracked(&state, id).await);
    };
    if lease_state != LeaseState::Queued {
        return Err(AppError::Conflict(format!(
            "lease {} is active; kill it instead",
            id.0
        )));
    }
    ledger.end(id, EndCause::Removed, now)?;
    state
        .with_db(move |conn| {
            repo::end_lease(
                conn,
                id,
                EndCause::Removed,
                now,
                "removed from the queue by the user",
            )
        })
        .await?;
    tracing::info!(lease = id.0, "lease removed from the queue by the user");
    state.notify_changes();
    // The removed lease may have held up the ones behind it.
    state.tick(&mut ledger).await?;
    drop(ledger);
    let lease = ended_lease(&state, id).await?;
    Ok(Json(RemoveResponse { lease }))
}

/// Kills and removals the session has not been told about yet, oldest first.
async fn notices(
    State(state): State<AppState>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<NoticesResponse>, AppError> {
    let notices = state
        .with_db(move |conn| repo::undelivered_notices(conn, &owner.session))
        .await?;
    Ok(Json(NoticesResponse { notices }))
}

/// Records that the holder's session was told about the kill or removal of lease `id`.
async fn notice_delivered(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<DeliveredResponse>, AppError> {
    let id = LeaseId(id);
    stored_lease(&state, id, &owner.session).await?;
    let now = now_ms();
    let delivered = state
        .with_db(move |conn| repo::mark_notice_delivered(conn, id, now))
        .await?;
    Ok(Json(DeliveredResponse { delivered }))
}

/// Notices of every kind the session has not been told about yet, oldest first.
async fn session_notices(
    State(state): State<AppState>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<SessionNoticesResponse>, AppError> {
    let notices = state
        .with_db(move |conn| repo::undelivered_session_notices(conn, &owner.session))
        .await?;
    Ok(Json(SessionNoticesResponse { notices }))
}

/// Records that the session was told about notice `id`.
async fn session_notice_delivered(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<LeaseOwner>,
) -> Result<Json<DeliveredResponse>, AppError> {
    let id = NoticeId(id);
    let notice = state
        .with_db(move |conn| repo::get_session_notice(conn, id))
        .await?
        .ok_or_else(|| AppError::NotFound(format!("notice {} does not exist", id.0)))?;
    if notice.session != owner.session {
        return Err(AppError::Forbidden(format!(
            "notice {} belongs to another session",
            id.0
        )));
    }
    let now = now_ms();
    let delivered = state
        .with_db(move |conn| repo::mark_session_notice_delivered(conn, id, now))
        .await?;
    Ok(Json(DeliveredResponse { delivered }))
}

/// Stores a finished run. The lease already ended; losing the history row must not fail the
/// request that ended it, nor hide a benchmark's noise report from its holder.
pub(crate) async fn store_job_run(state: &AppState, job: JobRun) {
    let lease = job.lease_id.map_or(0, |id| id.0);
    if let Err(error) = state
        .with_db(move |conn| repo::insert_job_run(conn, &job))
        .await
    {
        tracing::error!(lease, "storing the job run failed: {error:#}");
    }
}

pub(crate) fn tracked(ledger: &Ledger, id: LeaseId) -> Option<&Lease> {
    ledger.leases().iter().find(|lease| lease.id == id)
}

/// Why a request on lease `id` fails once the ledger no longer tracks it: it ended, or it
/// never existed.
pub(crate) async fn untracked(state: &AppState, id: LeaseId) -> AppError {
    match state.with_db(move |conn| repo::get_lease(conn, id)).await {
        Ok(Some(lease)) => AppError::Conflict(format!(
            "lease {} has already ended ({})",
            id.0,
            lease
                .end_cause
                .map_or(lease.state.as_str(), EndCause::as_str)
        )),
        Ok(None) => AppError::NotFound(format!("lease {} does not exist", id.0)),
        Err(error) => error.into(),
    }
}

pub(crate) async fn ended_lease(state: &AppState, id: LeaseId) -> Result<Lease, AppError> {
    Ok(state
        .with_db(move |conn| repo::get_lease(conn, id))
        .await?
        .ok_or_else(|| anyhow!("lease {} vanished from the database", id.0))?)
}

/// The history row of a lease that ran until its holder released it, the user killed it, or
/// the daemon ended it once its holder idled; leases whose holder vanished and removed leases
/// store none. Noise is kept for benchmarks only; other leases share the machine on purpose.
pub(crate) fn job_run(
    state: &AppState,
    lease: &Lease,
    run: &MeteredRun,
    cause: EndCause,
    ended_at_ms: i64,
) -> JobRun {
    JobRun {
        lease_id: Some(lease.id),
        session: Some(lease.holder.session.clone()),
        end_cause: Some(cause),
        fingerprint: history::fingerprint(&state.settings().classifier, &lease.label, &lease.cwd),
        command: lease.label.clone(),
        cwd: lease.cwd.clone(),
        declared: lease.profile,
        peak: run.holder_peak,
        lease_peak_ram_mb: state
            .finish_memory(lease.id)
            .filter(|memory| memory.complete)
            .map(|memory| memory.peak_mb),
        avg: run.holder_avg,
        busy: run.holder_busy,
        started_at_ms: lease.granted_at_ms.unwrap_or(lease.requested_at_ms),
        ended_at_ms,
        noise: (lease.kind == LeaseKind::BenchmarkExclusive).then_some(run.noise),
        overlapped: run.overlapped,
        ram_shrunk: lease.granted_profile().ram_mb < lease.asked_profile().ram_mb,
    }
}

/// A request's profile as the config resolves it.
#[derive(Debug)]
struct Resolved {
    /// What the request declares, before history raises it.
    profile: JobProfile,
    /// The class the profile was taken from, or `None` for a preset or custom profile.
    class: Option<JobClass>,
    /// The fewest cores the job may start with.
    min_cores: f32,
    /// The least RAM the job may start with, in MB; `None` fits its RAM whole.
    min_ram_mb: Option<u64>,
}

/// Resolves a class or preset through the config and checks the values. The core minimum is
/// `min_cores` when the request names one, else the class or preset's own, or for a custom
/// profile the default minimum, so a custom lease can be lowered like a class's. The RAM
/// minimum is `min_ram_mb` or the class or preset's own; neither has a default.
fn resolve_profile(
    config: &Config,
    spec: &ProfileSpec,
    min_cores: Option<f32>,
    min_ram_mb: Option<u64>,
) -> Result<Resolved, AppError> {
    let (sizing, class) = match spec {
        ProfileSpec::Class(class) => (*config.classes.get(*class), Some(*class)),
        ProfileSpec::Preset(name) => {
            let Some(sizing) = config.presets.get(name) else {
                let known: Vec<&str> = config.presets.names().collect();
                return Err(AppError::Validation(format!(
                    "unknown preset `{name}`; presets: {}",
                    known.join(", ")
                )));
            };
            (*sizing, None)
        }
        ProfileSpec::Custom(profile) => (Sizing::of(*profile), None),
        _ => return Err(AppError::Validation("unsupported profile form".to_owned())),
    };
    let profile = sizing.profile;
    if let Some(reason) = profile.invalid_reason() {
        return Err(AppError::Validation(format!("profile: {reason}")));
    }
    let min_cores = match min_cores {
        Some(min_cores) => {
            if let Some(reason) = profile.min_cores_reason(min_cores) {
                return Err(AppError::Validation(format!(
                    "{reason} ({min_cores} given, the profile has {} cores)",
                    profile.cores
                )));
            }
            min_cores
        }
        None => sizing.minimum(),
    };
    if let Some(min_ram_mb) = min_ram_mb
        && let Some(reason) = profile.min_ram_mb_reason(min_ram_mb)
    {
        return Err(AppError::Validation(format!(
            "{reason} ({min_ram_mb} given, the profile has {} MB)",
            profile.ram_mb
        )));
    }
    Ok(Resolved {
        profile,
        class,
        min_cores,
        min_ram_mb: min_ram_mb.or(sizing.min_ram_mb),
    })
}

async fn is_queued(state: &AppState, id: LeaseId) -> bool {
    let ledger = state.ledger.lock().await;
    ledger
        .leases()
        .iter()
        .any(|lease| lease.id == id && lease.state == LeaseState::Queued)
}

/// Why `lease` runs or waits, from the ledger while it tracks the lease.
pub(crate) async fn lease_verdict(state: &AppState, lease: &Lease) -> Verdict {
    let explained = {
        let ledger = state.ledger.lock().await;
        state
            .latest()
            .and_then(|latest| ledger.verdict_for(lease.id, &latest.snapshot, now_ms()))
    };
    explained.unwrap_or_else(|| {
        let action = lease.end_cause.and_then(EndCause::user_action);
        let reason = match (lease.state, action) {
            (LeaseState::Queued, _) => "waiting for the first machine sample".to_owned(),
            (_, Some(action)) => action.to_owned(),
            // Granted while the session was not waiting, then ended unused: the command still
            // has to run, so it needs a new lease.
            (LeaseState::Expired, _) if lease.granted_at_ms.is_some() => {
                "allotd ended this lease after it started, because no command ran under it while \
                 the session was idle or its heartbeat stopped; the command did not run under it"
                    .to_owned()
            }
            _ => format!("lease is {}", lease.state.as_str()),
        };
        Verdict {
            fits: false,
            reasons: vec![reason],
            wait_estimate_secs: None,
            benchmark: None,
        }
    })
}

/// A lease from the database, refused when it belongs to another session.
async fn stored_lease(
    state: &AppState,
    id: LeaseId,
    session: &SessionKey,
) -> Result<Lease, AppError> {
    let lease = state
        .with_db(move |conn| repo::get_lease(conn, id))
        .await?
        .ok_or_else(|| AppError::NotFound(format!("lease {} does not exist", id.0)))?;
    if &lease.holder.session != session {
        return Err(LedgerError::NotOwner(id).into());
    }
    Ok(lease)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acquire_holds_a_request_as_long_as_the_hook_may_wait() {
        assert_eq!(
            MAX_ACQUIRE_WAIT.as_secs(),
            allot_shared::config::MAX_HOOK_WAIT_SECS
        );
    }

    #[test]
    fn test_resolve_profile_takes_a_named_ram_minimum_over_the_config_and_has_no_default() {
        let mut config = Config::default();
        config.classes.cpu_heavy.min_ram_mb = Some(1_024);
        let custom = ProfileSpec::Custom(config.classes.cpu_heavy.profile);
        let minimum = |spec, min_ram_mb| {
            resolve_profile(&config, spec, None, min_ram_mb).map(|resolved| resolved.min_ram_mb)
        };
        let heavy = ProfileSpec::Class(JobClass::CpuHeavy);
        let mixed = ProfileSpec::Class(JobClass::Mixed);

        assert_eq!(minimum(&heavy, None).unwrap(), Some(1_024));
        assert_eq!(minimum(&heavy, Some(2_048)).unwrap(), Some(2_048));
        assert_eq!(minimum(&mixed, None).unwrap(), None);
        assert_eq!(minimum(&custom, None).unwrap(), None);
        for min_ram_mb in [0, 4_097] {
            let refused = minimum(&heavy, Some(min_ram_mb));
            assert!(
                matches!(&refused, Err(AppError::Validation(why)) if why.contains("min_ram_mb")),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn test_start_minimum_ram_never_exceeds_the_reserved_ram_and_stays_unset() {
        let profile = Config::default().classes.cpu_heavy.profile;
        assert_eq!(start_minimum_ram(Some(8_192), &profile), Some(4_096));
        assert_eq!(start_minimum_ram(Some(1_024), &profile), Some(1_024));
        assert_eq!(start_minimum_ram(None, &profile), None);
    }

    #[test]
    fn test_clipped_keeps_short_text_and_cuts_long_text_to_the_limit() {
        assert_eq!(clipped("cargo build".to_owned(), 512), "cargo build");
        assert_eq!(clipped("abcdef".to_owned(), 6), "abcdef");
        assert_eq!(clipped("abcdefg".to_owned(), 6), "abcde\u{2026}");
        let heredoc = "\u{e9}".repeat(40_000);
        let cut = clipped(heredoc, MAX_LABEL_CHARS);
        assert_eq!(cut.chars().count(), MAX_LABEL_CHARS);
        assert!(cut.ends_with('\u{2026}'));
    }

    #[test]
    fn test_cwd_openable_whole_path_is_openable() {
        assert!(cwd_openable(r"C:\Users\dev\Projects\alpha"));
        assert!(cwd_openable("/home/dev/projects/caf\u{e9}\u{2026}"));
        assert!(cwd_openable(&"a".repeat(MAX_CWD_CHARS)));
    }

    #[test]
    fn test_cwd_openable_empty_or_clipped_is_not() {
        assert!(!cwd_openable(""));
        let clipped_cwd = clipped(format!("/{}", "a".repeat(MAX_CWD_CHARS)), MAX_CWD_CHARS);
        assert!(!cwd_openable(&clipped_cwd));
    }

    #[test]
    fn test_same_secret_needs_every_byte_and_the_length() {
        assert!(same_secret("token-abc", "token-abc"));
        assert!(!same_secret("token-abd", "token-abc"));
        assert!(!same_secret("token-ab", "token-abc"));
        assert!(!same_secret("", "token-abc"));
    }

    #[test]
    fn test_is_local_host_takes_loopback_names_on_this_port_only() {
        assert!(is_local_host("127.0.0.1:47823", 47_823));
        assert!(is_local_host("LocalHost:47823", 47_823));
        assert!(!is_local_host("127.0.0.1:47824", 47_823));
        assert!(!is_local_host("127.0.0.1", 47_823));
        assert!(!is_local_host("rebound.example:47823", 47_823));
    }
}
