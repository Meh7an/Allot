//! `POST /leases/{id}/answer`: answers to a resize of a running lease.
//!
//! allotd resizes first and tells after, so leaving a resize unanswered accepts it. An answer
//! asks for more cores, keeps the size the lease had before allotd's last resize, or pins the
//! job's size in `config.toml` for every later run. Each holds the lease: asking for more and
//! keeping stop resizing for the rest of the run, and a pin stops lowering. The holder's
//! session answers with its `session`; without one the answer is the user's, from a panel or
//! the CLI, and the session is told of any resize it makes.

use allot_core::history;
use allot_shared::{
    api::{AnswerOwner, AnswerRequest, AnswerResponse, ResizeAnswer},
    config::ResizePin,
    types::{Lease, LeaseId, LeaseKind, LeaseResize, LeaseState, ResizeCause, ResizeHold},
};
use axum::{
    Json,
    extract::{Path, Query, State},
};

use crate::{
    db::repo,
    error::AppError,
    routes::{tracked, untracked},
    settings,
    state::{AppState, now_ms},
};

// Sizes closer than this are the same size.
const EPSILON: f64 = 1e-6;

/// Answers a resize of the active lease `id`.
pub(crate) async fn answer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(owner): Query<AnswerOwner>,
    Json(request): Json<AnswerRequest>,
) -> Result<Json<AnswerResponse>, AppError> {
    let id = LeaseId(id);
    if let Some(cores) = request.cores
        && !(cores.is_finite() && cores > 0.0)
    {
        return Err(AppError::Validation(
            "cores must be a positive number".to_owned(),
        ));
    }
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    let lease = answerable(&state, id, &owner).await?;
    // Stored before the lease changes, so a pin the file refuses changes nothing.
    let pin = match request.answer {
        ResizeAnswer::Pin => {
            let pin = ResizePin {
                ram_mb: None,
                job: history::fingerprint(&state.settings().classifier, &lease.label, &lease.cwd),
                cores: request.cores.unwrap_or_else(|| lease.asked_profile().cores),
            };
            settings::store_pin(&state, pin.clone()).await?;
            Some(pin)
        }
        _ => None,
    };

    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    let Some(lease) = tracked(&ledger, id).cloned() else {
        drop(ledger);
        return Err(untracked(&state, id).await);
    };
    check(&lease, &owner)?;
    let plan = plan(&lease, request, pin.as_ref())?;
    let from_cores = f64::from(lease.profile.cores);
    let resize = match plan.to_cores {
        Some(to_cores) if f64::from(to_cores) > from_cores + EPSILON => {
            ledger.grow_for_answer(id, to_cores, plan.cause, &latest.snapshot, now)?
        }
        Some(to_cores) if f64::from(to_cores) < from_cores - EPSILON => {
            Some(ledger.resize(id, to_cores, plan.cause, None, now)?)
        }
        _ => None,
    };
    let lease = ledger.hold(id, plan.hold)?.clone();
    let notify = owner.session.is_none();
    // Written under the ledger lock, so a sample's resize cannot land between the two.
    state
        .with_db(move |conn| repo::answer_resize(conn, id, resize.as_ref(), plan.hold, now, notify))
        .await?;
    tracing::info!(
        lease = id.0,
        answer = ?request.answer,
        by = if notify { "user" } else { "holder" },
        from = from_cores,
        to = lease.profile.cores,
        hold = plan.hold.as_str(),
        "resize answered"
    );
    state.notify_changes();
    if resize.is_some_and(|resize| resize.to_cores < resize.from_cores) {
        // The room it gave back may let queued leases start.
        state.tick(&mut ledger).await?;
    }
    drop(ledger);
    Ok(Json(AnswerResponse { lease, resize, pin }))
}

/// The tracked lease `id` when `owner` may answer a resize of it.
async fn answerable(state: &AppState, id: LeaseId, owner: &AnswerOwner) -> Result<Lease, AppError> {
    let ledger = state.ledger.lock().await;
    let Some(lease) = tracked(&ledger, id).cloned() else {
        drop(ledger);
        return Err(untracked(state, id).await);
    };
    drop(ledger);
    check(&lease, owner)?;
    Ok(lease)
}

/// Refuses an answer from a session that does not hold `lease`, or for a lease allotd never
/// resizes.
fn check(lease: &Lease, owner: &AnswerOwner) -> Result<(), AppError> {
    let id = lease.id.0;
    if owner
        .session
        .as_ref()
        .is_some_and(|session| *session != lease.holder.session)
    {
        return Err(AppError::Forbidden(format!(
            "lease {id} belongs to another session"
        )));
    }
    if lease.state != LeaseState::Active {
        return Err(AppError::Conflict(format!(
            "lease {id} is not running yet; only a running lease is resized"
        )));
    }
    if lease.kind != LeaseKind::Normal || lease.min_cores.is_none() {
        return Err(AppError::Conflict(format!(
            "lease {id} is never resized, so there is nothing to answer"
        )));
    }
    Ok(())
}

/// What an answer does to a lease.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// The size to resize to, as far as the room allows; `None` keeps the size.
    to_cores: Option<f32>,
    /// The cause the resize records.
    cause: ResizeCause,
    /// The hold the lease takes.
    hold: ResizeHold,
}

fn plan(lease: &Lease, request: AnswerRequest, pin: Option<&ResizePin>) -> Result<Plan, AppError> {
    let current = lease.profile.cores;
    let floor = lease.min_cores.unwrap_or(current);
    match request.answer {
        ResizeAnswer::More => {
            let wanted = request.cores.unwrap_or_else(|| lease.asked_profile().cores);
            if f64::from(wanted) <= f64::from(current) + EPSILON {
                return Err(AppError::Validation(format!(
                    "lease {} already holds {current} cores; ask for more than that",
                    lease.id.0
                )));
            }
            Ok(Plan {
                to_cores: Some(wanted),
                cause: ResizeCause::AskedMore,
                hold: ResizeHold::Held,
            })
        }
        ResizeAnswer::Keep => Ok(Plan {
            to_cores: last_measured_resize(lease).map(|resize| resize.from_cores.max(floor)),
            cause: ResizeCause::Kept,
            hold: ResizeHold::Held,
        }),
        ResizeAnswer::Pin => Ok(Plan {
            to_cores: pin.map(|pin| pin.cores.max(floor)),
            cause: ResizeCause::Pinned,
            // A run already held for good keeps that hold.
            hold: match lease.resize_hold {
                Some(ResizeHold::Held) => ResizeHold::Held,
                _ => ResizeHold::Pinned,
            },
        }),
        _ => Err(AppError::Validation(
            "this allotd does not know that answer".to_owned(),
        )),
    }
}

/// The newest resize allotd made from what `lease` measured, which `keep` undoes.
fn last_measured_resize(lease: &Lease) -> Option<&LeaseResize> {
    lease
        .resizes
        .iter()
        .rev()
        .find(|resize| !resize.cause.is_answer())
}
