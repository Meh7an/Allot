//! `POST /leases/{id}/answer`: answers to a resize of a running lease.
//!
//! allotd resizes first and tells after, so leaving a resize unanswered accepts it. An answer
//! asks for more, keeps the size the lease had before allotd's last resize, or pins the job's
//! size in `config.toml` for every later run; each covers cores and RAM. Each holds the lease:
//! asking for more and keeping stop resizing for the rest of the run, and a pin stops lowering.
//! The holder's session answers with its `session`; without one the answer is the user's, from a
//! panel or the CLI, and the session is told of any resize it makes.

use allot_core::{history, ledger::Size};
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
    if request.ram_mb == Some(0) {
        return Err(AppError::Validation("ram_mb must be above 0".to_owned()));
    }
    let latest = state.latest().ok_or(AppError::Unavailable)?;
    let lease = answerable(&state, id, &owner).await?;
    // Stored before the lease changes, so a pin the file refuses changes nothing.
    let pin = match request.answer {
        ResizeAnswer::Pin => {
            let asked = lease.asked_profile();
            let pin = ResizePin {
                job: history::fingerprint(&state.settings().classifier, &lease.label, &lease.cwd),
                cores: request.cores.unwrap_or(asked.cores),
                ram_mb: Some(request.ram_mb.unwrap_or(asked.ram_mb)),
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
    let from = lease.profile;
    let resize = ledger.resize_for_answer(id, &plan.to, plan.cause, &latest.snapshot, now)?;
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
        from_cores = from.cores,
        to_cores = lease.profile.cores,
        from_ram_mb = from.ram_mb,
        to_ram_mb = lease.profile.ram_mb,
        hold = plan.hold.as_str(),
        "resize answered"
    );
    state.notify_changes();
    if lease.profile.cores < from.cores || lease.profile.ram_mb < from.ram_mb {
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
    /// The size to resize to, as far as the room allows; a resource that is `None` keeps its
    /// size.
    to: Size,
    /// The cause the resize records.
    cause: ResizeCause,
    /// The hold the lease takes.
    hold: ResizeHold,
}

fn plan(lease: &Lease, request: AnswerRequest, pin: Option<&ResizePin>) -> Result<Plan, AppError> {
    let floor_cores = lease.min_cores.unwrap_or(lease.profile.cores);
    let floor_ram_mb = lease.min_ram_mb.unwrap_or(0);
    match request.answer {
        ResizeAnswer::More => Ok(Plan {
            to: more(lease, &request)?,
            cause: ResizeCause::AskedMore,
            hold: ResizeHold::Held,
        }),
        ResizeAnswer::Keep => {
            let last = last_measured_resize(lease);
            let from_ram_mb = last.and_then(|resize| resize.from_ram_mb);
            Ok(Plan {
                to: Size {
                    cores: last.map(|resize| resize.from_cores.max(floor_cores)),
                    ram_mb: from_ram_mb.map(|mb| mb.max(floor_ram_mb)),
                },
                cause: ResizeCause::Kept,
                hold: ResizeHold::Held,
            })
        }
        ResizeAnswer::Pin => Ok(Plan {
            to: Size {
                cores: pin.map(|pin| pin.cores.max(floor_cores)),
                ram_mb: pin
                    .and_then(|pin| pin.ram_mb)
                    .map(|mb| mb.max(floor_ram_mb)),
            },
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

/// The size `more` grows `lease` to: what `request` names, else what the lease asked for. A
/// resource already that large stays as it is, as long as the other one grows.
fn more(lease: &Lease, request: &AnswerRequest) -> Result<Size, AppError> {
    let (held, asked) = (lease.profile, lease.asked_profile());
    let above = |cores: &f32| f64::from(*cores) > f64::from(held.cores) + EPSILON;
    let cores = Some(request.cores.unwrap_or(asked.cores)).filter(above);
    let ram_mb = Some(request.ram_mb.unwrap_or(asked.ram_mb)).filter(|mb| *mb > held.ram_mb);
    if cores.is_none() && ram_mb.is_none() {
        return Err(AppError::Validation(format!(
            "lease {} already holds {} cores and {} MB of RAM; ask for more than that",
            lease.id.0, held.cores, held.ram_mb
        )));
    }
    Ok(Size { cores, ram_mb })
}

/// The newest resize allotd made from what `lease` measured, which `keep` undoes.
fn last_measured_resize(lease: &Lease) -> Option<&LeaseResize> {
    lease
        .resizes
        .iter()
        .rev()
        .find(|resize| !resize.cause.is_answer())
}
