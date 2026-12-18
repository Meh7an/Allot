//! Automatic leases in the daemon: the hooks' reports about tool calls, the request of a hook
//! that may be killed while it waits, and the end of a lease whose command is over.
//!
//! What ends a lease is decided in [`allot_core::automatic`]; this stores it and frees the room.

use allot_core::{
    automatic::CallEnd,
    binding,
    ledger::{Ledger, LedgerError},
};
use allot_shared::{
    api::{AcquireRequest, AcquireResponse, CallEndedRequest, CallNotStartedRequest, StopRequest},
    types::{BoundProcess, EndCause, JobRun, Lease, LeaseId, LeaseKind, LeaseState},
};
use axum::{Json, extract::State, http::StatusCode};
use tokio::runtime::Handle;

use crate::{
    db::repo,
    error::AppError,
    routes,
    state::{AppState, Latest, now_ms},
};

/// Refuses a request that marks itself automatic with a call that cannot be matched later.
/// An automatic lease is for one command of a recognised class, so a benchmark is no case for
/// it, and a call that has only just been asked for has no background task. Claude cannot be told
/// in time to narrow the command, so the lease never starts on less RAM.
pub(crate) fn check_request(request: &AcquireRequest) -> Result<(), AppError> {
    let Some(call) = &request.automatic else {
        return Ok(());
    };
    let refused = |why: &str| Err(AppError::Validation(why.to_owned()));
    if call.tool_use_id.trim().is_empty() {
        return refused("an automatic lease names the tool call it is for");
    }
    if call.background_task_id.is_some() {
        return refused("a request for an automatic lease has no background task yet");
    }
    if call
        .agent_id
        .as_deref()
        .is_some_and(|agent| agent.trim().is_empty())
    {
        return refused("agent_id must not be empty; leave it out for the session's own turn");
    }
    if request.kind == LeaseKind::BenchmarkExclusive {
        return refused("a benchmark lease is never automatic");
    }
    if request.min_ram_mb.is_some() {
        return refused("an automatic lease never starts with less RAM, so it has no min_ram_mb");
    }
    Ok(())
}

/// The request of a hook that waits for an automatic lease. Claude Code kills the hook when the
/// user cancels the call, which closes the connection and drops the handler; the lease is then
/// nobody's, and ends with this guard unless the handler [answered](HookWait::answer).
#[derive(Debug)]
pub(crate) struct HookWait {
    state: AppState,
    runtime: Handle,
    id: LeaseId,
    answered: bool,
}

impl HookWait {
    /// Guards the request of lease `id`, just stored. Call it on the async runtime.
    pub(crate) fn new(state: &AppState, id: LeaseId) -> Self {
        Self {
            state: state.clone(),
            runtime: Handle::current(),
            id,
            answered: false,
        }
    }

    /// Makes `response` the hook's answer. When it says the lease is still queued, the hook
    /// blocks its call, so the lease keeps its place for the call that claims it. A lease granted
    /// since the response was made is the waiting call's, and the answer then says so.
    pub(crate) async fn answer(
        mut self,
        mut response: AcquireResponse,
    ) -> Result<AcquireResponse, AppError> {
        if response.lease.state == LeaseState::Queued {
            let handed_over = self.state.ledger.lock().await.hand_over(self.id);
            if !handed_over {
                response.lease = routes::ended_lease(&self.state, self.id).await?;
                response.verdict = routes::lease_verdict(&self.state, &response.lease).await;
            }
        }
        self.answered = true;
        Ok(response)
    }
}

impl Drop for HookWait {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let (state, id) = (self.state.clone(), self.id);
        self.runtime.spawn(async move {
            if let Err(error) = drop_request(&state, id).await {
                tracing::error!(lease = id.0, "dropping a hook's request failed: {error:#}");
            }
        });
    }
}

/// Ends lease `id`, whose hook was killed: its call never starts, so a lease granted meanwhile
/// would run nothing.
async fn drop_request(state: &AppState, id: LeaseId) -> anyhow::Result<()> {
    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    match ledger.end(id, EndCause::Expired, now) {
        // The handler may have been dropped between storing the lease and queueing it.
        Ok(_) | Err(LedgerError::NotFound(_)) => {}
        Err(error) => return Err(error.into()),
    }
    let dropped = state
        .with_db(move |conn| {
            let open = repo::get_lease(conn, id)?.is_some_and(|lease| {
                matches!(lease.state, LeaseState::Queued | LeaseState::Active)
            });
            if open {
                let reason = "the hook that waited for it is gone";
                repo::end_lease(conn, id, EndCause::Expired, now, reason)?;
            }
            Ok(open)
        })
        .await?;
    state.take_request(id);
    if dropped {
        tracing::info!(lease = id.0, "request dropped: its hook is gone");
        state.notify_changes();
        // The dropped lease may have held up the ones behind it.
        state.tick(&mut ledger).await?;
    }
    Ok(())
}

/// Records that a tool call ended, as the PostToolUse hook reports it. Its automatic lease ends
/// with it, unless the call left its command running: the lease then stays until that is over.
/// For other leases, a binding of the call that has no root yet takes none.
pub(crate) async fn call_ended(
    State(state): State<AppState>,
    Json(request): Json<CallEndedRequest>,
) -> Result<StatusCode, AppError> {
    let now = now_ms();
    let CallEndedRequest {
        session,
        tool_use_id,
        background_task_id,
    } = request;
    let mut ledger = state.ledger.lock().await;
    if let Some(task_id) = background_task_id {
        let left = ledger
            .call_left_running(&session, &tool_use_id, &task_id, now)
            .cloned();
        if let Some(lease) = left {
            tracing::info!(lease = lease.id.0, task_id, "command left running");
            store_call(&state, &lease).await?;
        }
        return Ok(StatusCode::NO_CONTENT);
    }
    ledger.end_call(&session, &tool_use_id);
    if let Some(id) = ledger.lease_of_call(&session, &tool_use_id) {
        end_at_once(&state, ledger, id, CallEnd::Ended, now).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Records that the command of a tool call will never start, as after a denied permission, or,
/// without a call, that the user interrupted the session's turn.
pub(crate) async fn call_not_started(
    State(state): State<AppState>,
    Json(request): Json<CallNotStartedRequest>,
) -> Result<StatusCode, AppError> {
    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    match &request.tool_use_id {
        Some(tool_use_id) => {
            if let Some(id) = ledger.call_not_started(&request.session, tool_use_id, now) {
                end_at_once(&state, ledger, id, CallEnd::NotStarted, now).await?;
            }
        }
        None => ledger.interrupted(&request.session, now),
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Records that a turn of a session or of one of its subagents ended.
pub(crate) async fn calls_stopped(
    State(state): State<AppState>,
    Json(request): Json<StopRequest>,
) -> StatusCode {
    state.ledger.lock().await.turn_ended(
        &request.session,
        request.agent_id.as_deref(),
        &request.background_task_ids,
        now_ms(),
    );
    StatusCode::NO_CONTENT
}

/// Stores the call the automatic `lease` is for and what is bound to it. Call it under the
/// ledger lock, so a sample cannot store an older state after it.
pub(crate) async fn store_call(state: &AppState, lease: &Lease) -> anyhow::Result<()> {
    let (id, call, bindings) = (lease.id, lease.automatic.clone(), lease.bindings.clone());
    state
        .with_db(move |conn| {
            if let Some(call) = &call {
                repo::set_automatic_call(conn, id, call)?;
            }
            repo::set_bindings(conn, id, &bindings)?;
            Ok(())
        })
        .await
}

/// Ends the automatic lease `id` for a hook's report and lets queued leases have its room.
async fn end_at_once(
    state: &AppState,
    mut ledger: tokio::sync::MutexGuard<'_, Ledger>,
    id: LeaseId,
    why: CallEnd,
    now: i64,
) -> anyhow::Result<()> {
    let run = end(state, &mut ledger, id, why, now).await?;
    state.tick(&mut ledger).await?;
    drop(ledger);
    if let Some(run) = run {
        routes::store_job_run(state, run).await;
    }
    Ok(())
}

/// Ends the automatic lease `id` in the ledger and the database, and returns its history row to
/// store when its command ran to its end. The run starts with the command where a sample saw
/// it, so the time a permission prompt took does not count.
async fn end(
    state: &AppState,
    ledger: &mut Ledger,
    id: LeaseId,
    why: CallEnd,
    now: i64,
) -> anyhow::Result<Option<JobRun>> {
    let command_start_ms = ledger.command_start_ms(id);
    let released = ledger.end(id, why.cause(), now)?;
    let run = released
        .run
        .as_ref()
        .filter(|_| why.is_whole_run())
        .map(|run| {
            let run = routes::job_run(state, &released.lease, run, why.cause(), now);
            let started_at_ms = command_start_ms
                .unwrap_or(run.started_at_ms)
                .max(run.started_at_ms)
                .min(now);
            JobRun {
                started_at_ms,
                ..run
            }
        });
    state
        .with_db(move |conn| repo::end_lease(conn, id, why.cause(), now, why.reason()))
        .await?;
    state.take_request(id);
    tracing::info!(lease = id.0, reason = why.reason(), "automatic lease ended");
    state.notify_changes();
    Ok(run)
}

/// Looks for the commands of the active automatic leases in the sample `latest`, stores the
/// processes it finds, ends the leases whose command is over, and returns their history rows.
pub(crate) async fn follow(
    state: &AppState,
    ledger: &mut Ledger,
    latest: &Latest,
) -> anyhow::Result<Vec<JobRun>> {
    let now = now_ms();
    let changes = ledger.observe_calls(&latest.processes, now);
    for (id, root) in changes.roots {
        let Some(lease) = routes::tracked(ledger, id) else {
            continue;
        };
        if let Some(root) = root {
            tracing::info!(lease = id.0, pid = root.pid, "command process found");
            // The lease's job, made at the grant, holds nothing an older shell does.
            if started_before_grant(lease, root) {
                state.memory.doubt(id);
            }
        }
        store_call(state, lease).await?;
    }
    if changes.over.is_empty() {
        return Ok(Vec::new());
    }
    let mut runs = Vec::new();
    for (id, why) in changes.over {
        runs.extend(end(state, ledger, id, why, now).await?);
    }
    // The freed room may let queued leases start right away.
    state.tick(ledger).await?;
    Ok(runs)
}

/// Whether `root` is a shell that had started before `lease` was granted.
pub(crate) fn started_before_grant(lease: &Lease, root: BoundProcess) -> bool {
    let started_ms = i64::try_from(root.start_time)
        .unwrap_or(i64::MAX)
        .saturating_mul(1_000);
    lease
        .granted_at_ms
        .is_some_and(|granted| started_ms < granted.saturating_sub(binding::START_TOLERANCE_MS))
}
