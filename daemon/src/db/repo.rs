//! Queries over leases, their audit trail and notices, job history, and installation facts.
//!
//! Every function takes a plain connection so callers decide the transaction scope. Functions
//! that write a lease and its event do so in one transaction, so the audit trail cannot drift
//! from the lease row. Functions that read a lease do too, so its size, bindings and resizes
//! are of one moment.

use std::collections::HashMap;

use allot_shared::{
    api::{LeaseQuery, RunStats},
    config::RetentionConfig,
    types::{
        AutomaticCall, EndCause, Holder, JobClass, JobProfile, JobRun, Lease, LeaseBinding,
        LeaseId, LeaseKind, LeaseResize, LeaseState, NoticeId, ResizeHold, SessionKey,
    },
    ui::{EndedLease, Notice, NoticeKind, NoticeLease, RecentRun, SessionNotice, UnleasedLoad},
};
use anyhow::{Context, bail};
use diesel::prelude::*;

use super::{
    models::{
        BindingRow, JobRunRow, LeaseEventRow, LeaseRow, NewBindingRow, NewJobRunRow,
        NewLeaseEventRow, NewLeaseRow, NewNoticeRow, NewResizeRow, NoticeRow, ResizeRow,
    },
    schema::{job_runs, lease_bindings, lease_events, lease_resizes, leases, meta, notices},
};

/// A lease about to be stored. It is stored as `Queued`; [`transition_lease`] moves it on.
#[derive(Debug, Clone, PartialEq)]
pub struct LeaseDraft {
    /// Session asking for the lease.
    pub holder: Holder,
    /// How the lease shares the machine.
    pub kind: LeaseKind,
    /// Class the profile was taken from, or `None` for a custom profile.
    pub class: Option<JobClass>,
    /// Resources asked for; the lease records its cores and RAM as asked, and reserves them
    /// until a grant shrinks them.
    pub profile: JobProfile,
    /// The fewest cores the lease may start with, at most `profile.cores`.
    pub min_cores: f32,
    /// The least RAM the lease may start with, in MB, at most `profile.ram_mb`; `None` when
    /// nothing named a minimum.
    pub min_ram_mb: Option<u64>,
    /// Cores the request declared before history lowered them; `None` when history did not
    /// lower them.
    pub declared_cores: Option<f32>,
    /// What the lease is for, usually the command that will run.
    pub label: String,
    /// Working directory of the command, or empty when unknown.
    pub cwd: String,
    /// When the lease was requested, in milliseconds since the Unix epoch.
    pub requested_at_ms: i64,
    /// First heartbeat deadline.
    pub expires_at_ms: i64,
    /// [`ResizeHold::Pinned`] when the lease's job is pinned; `None` otherwise.
    pub resize_hold: Option<ResizeHold>,
    /// The tool call the lease is for when the hook took it; `None` for a session's own.
    pub automatic: Option<AutomaticCall>,
}

/// One entry of a lease's audit trail.
#[derive(Debug, Clone, PartialEq)]
pub struct LeaseEvent {
    /// Lease the event belongs to.
    pub lease_id: LeaseId,
    /// When the transition happened, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// State before the transition, or `None` for the lease's creation.
    pub from_state: Option<LeaseState>,
    /// State after the transition.
    pub to_state: LeaseState,
    /// Why the transition happened, for example `granted` or `holder process exited`.
    pub reason: String,
}

/// Stores a new `Queued` lease and its creation event.
///
/// # Errors
///
/// Returns an error when a value does not fit its column or the database write fails.
pub fn insert_lease(conn: &mut SqliteConnection, draft: &LeaseDraft) -> anyhow::Result<Lease> {
    conn.transaction(|conn| {
        let row = diesel::insert_into(leases::table)
            .values(NewLeaseRow::from_draft(draft)?)
            .returning(LeaseRow::as_returning())
            .get_result(conn)?;
        let lease = Lease::try_from(row)?;
        append_event(
            conn,
            lease.id,
            lease.requested_at_ms,
            None,
            lease.state,
            "requested",
        )?;
        Ok(lease)
    })
}

/// Returns the lease with `id`, if it exists.
///
/// # Errors
///
/// Returns an error when the query fails or the row holds values the shared types reject.
pub fn get_lease(conn: &mut SqliteConnection, id: LeaseId) -> anyhow::Result<Option<Lease>> {
    conn.transaction(|conn| {
        let Some(row) = leases::table
            .find(id.0)
            .select(LeaseRow::as_select())
            .first(conn)
            .optional()?
        else {
            return Ok(None);
        };
        let mut lease = [Lease::try_from(row)?];
        add_bindings(conn, &mut lease)?;
        add_resizes(conn, &mut lease)?;
        let [lease] = lease;
        Ok(Some(lease))
    })
}

/// Returns the leases matching every filter in `query`, oldest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn list_leases(conn: &mut SqliteConnection, query: &LeaseQuery) -> anyhow::Result<Vec<Lease>> {
    let mut select = leases::table
        .select(LeaseRow::as_select())
        .order(leases::id.asc())
        .into_boxed();
    if let Some(session) = &query.session {
        select = select.filter(leases::session_id.eq(session.0.as_str()));
    }
    if let Some(state) = query.state {
        select = select.filter(leases::state.eq(state.as_str()));
    }
    conn.transaction(|conn| {
        let mut found = select
            .load(conn)?
            .into_iter()
            .map(Lease::try_from)
            .collect::<anyhow::Result<Vec<_>>>()?;
        add_bindings(conn, &mut found)?;
        add_resizes(conn, &mut found)?;
        Ok(found)
    })
}

/// The working directory of the newest lease of `session` that named one, which names the
/// session's project.
///
/// # Errors
///
/// Returns an error when the query fails.
pub fn latest_cwd(
    conn: &mut SqliteConnection,
    session: &SessionKey,
) -> anyhow::Result<Option<String>> {
    Ok(leases::table
        .filter(leases::session_id.eq(session.0.as_str()))
        .filter(leases::cwd.ne(""))
        .order(leases::id.desc())
        .select(leases::cwd)
        .first(conn)
        .optional()?)
}

/// Moves a lease to `to_state` and records the transition. Entering `Active` sets
/// `granted_at_ms`; entering `Released` or `Expired` sets `ended_at_ms` and the cause of the
/// same name. [`end_lease`] records the other causes.
///
/// Whether the transition is allowed is the ledger's decision; this only records it.
/// Returns `None` when no lease has `id`.
///
/// # Errors
///
/// Returns an error when the database write fails; nothing is changed in that case.
pub fn transition_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    to_state: LeaseState,
    at_ms: i64,
    reason: &str,
) -> anyhow::Result<Option<Lease>> {
    let cause = match to_state {
        LeaseState::Released => Some(EndCause::Released),
        LeaseState::Expired => Some(EndCause::Expired),
        _ => None,
    };
    change_state(conn, id, to_state, cause, at_ms, reason)
}

/// Ends a lease with `cause`, in the state [`EndCause::ended_state`] names, and records the
/// transition. A kill or removal becomes a notice for the holder's session.
///
/// Returns `None` when no lease has `id`.
///
/// # Errors
///
/// Returns an error when the database write fails; nothing is changed in that case.
pub fn end_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    cause: EndCause,
    at_ms: i64,
    reason: &str,
) -> anyhow::Result<Option<Lease>> {
    change_state(conn, id, cause.ended_state(), Some(cause), at_ms, reason)
}

fn change_state(
    conn: &mut SqliteConnection,
    id: LeaseId,
    to_state: LeaseState,
    cause: Option<EndCause>,
    at_ms: i64,
    reason: &str,
) -> anyhow::Result<Option<Lease>> {
    conn.transaction(|conn| {
        let Some(current) = get_lease(conn, id)? else {
            return Ok(None);
        };
        let granted_at_ms = match to_state {
            LeaseState::Active => Some(at_ms),
            _ => current.granted_at_ms,
        };
        let ended_at_ms = match to_state {
            LeaseState::Released | LeaseState::Expired => Some(at_ms),
            _ => current.ended_at_ms,
        };
        let end_cause = cause.or(current.end_cause);
        let row = diesel::update(leases::table.find(id.0))
            .set((
                leases::state.eq(to_state.as_str()),
                leases::granted_at_ms.eq(granted_at_ms),
                leases::ended_at_ms.eq(ended_at_ms),
                leases::end_cause.eq(end_cause.map(EndCause::as_str)),
            ))
            .returning(LeaseRow::as_returning())
            .get_result(conn)?;
        append_event(conn, id, at_ms, Some(current.state), to_state, reason)?;
        let lease = Lease {
            bindings: current.bindings,
            resizes: current.resizes,
            ..Lease::try_from(row)?
        };
        if let Some(kind) = cause.and_then(NoticeKind::of_end) {
            diesel::insert_or_ignore_into(notices::table)
                .values(NewNoticeRow::lease_end(&lease, kind, at_ms))
                .execute(conn)?;
        }
        Ok(Some(lease))
    })
}

/// Lowers the cores and RAM a lease reserves to those of `granted`, what its grant shrank it
/// to. What it asked for stays as it was. Returns `false` when no lease has `id`.
///
/// # Errors
///
/// Returns an error when the RAM does not fit its column or the database write fails.
pub fn shrink_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    granted: &JobProfile,
) -> anyhow::Result<bool> {
    let ram_mb = i64::try_from(granted.ram_mb).context("granted RAM is too large to store")?;
    let updated = diesel::update(leases::table.find(id.0))
        .set((leases::cores.eq(granted.cores), leases::ram_mb.eq(ram_mb)))
        .execute(conn)?;
    Ok(updated == 1)
}

/// Resizes lease `id` to the cores and RAM of `resize` while it runs: stores the resize, records
/// it in the audit trail, and raises a resized notice for the holder's session. Its asked and
/// minimum sizes stay as they were. Returns the notice, or `None` when no lease has `id`.
///
/// Whether the resize is allowed is the ledger's decision; this only records it.
///
/// # Errors
///
/// Returns an error when the database write fails; nothing is changed in that case.
pub fn resize_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    resize: &LeaseResize,
) -> anyhow::Result<Option<SessionNotice>> {
    conn.transaction(|conn| {
        let Some(lease) = get_lease(conn, id)? else {
            return Ok(None);
        };
        store_resize(conn, &lease, resize, true)
    })
}

/// Records an answer to a resize of lease `id`: the resize it made, if any, and the hold it
/// puts on the lease, with both in the audit trail. The holder's session gets a resized notice
/// only when `notify`, as when the user answered rather than the session itself. Returns the
/// notice, or `None` when there is none or no lease has `id`.
///
/// # Errors
///
/// Returns an error when the database write fails; nothing is changed in that case.
pub fn answer_resize(
    conn: &mut SqliteConnection,
    id: LeaseId,
    resize: Option<&LeaseResize>,
    hold: ResizeHold,
    at_ms: i64,
    notify: bool,
) -> anyhow::Result<Option<SessionNotice>> {
    conn.transaction(|conn| {
        let Some(lease) = get_lease(conn, id)? else {
            return Ok(None);
        };
        let notice = match resize {
            Some(resize) => store_resize(conn, &lease, resize, notify)?,
            None => None,
        };
        diesel::update(leases::table.find(id.0))
            .set(leases::resize_hold.eq(hold.as_str()))
            .execute(conn)?;
        let reason = format!("resize hold set to {}", hold.as_str());
        append_event(conn, id, at_ms, Some(lease.state), lease.state, &reason)?;
        Ok(notice)
    })
}

/// Stores `resize` of `lease` and its audit event, and with `notify` its resized notice.
fn store_resize(
    conn: &mut SqliteConnection,
    lease: &Lease,
    resize: &LeaseResize,
    notify: bool,
) -> anyhow::Result<Option<SessionNotice>> {
    let id = lease.id;
    let to_ram_mb = resize.to_ram_mb.unwrap_or(lease.profile.ram_mb);
    let to_ram_mb = i64::try_from(to_ram_mb).context("resized RAM is too large to store")?;
    diesel::update(leases::table.find(id.0))
        .set((
            leases::cores.eq(resize.to_cores),
            leases::ram_mb.eq(to_ram_mb),
        ))
        .execute(conn)?;
    let resize_id = diesel::insert_into(lease_resizes::table)
        .values(NewResizeRow::new(id, resize)?)
        .returning(lease_resizes::id)
        .get_result::<i64>(conn)?;
    let reason = format!("resized {} ({})", resize.change(), resize.cause.as_str());
    append_event(
        conn,
        id,
        resize.at_ms,
        Some(lease.state),
        lease.state,
        &reason,
    )?;
    if !notify {
        return Ok(None);
    }
    let row = diesel::insert_into(notices::table)
        .values(NewNoticeRow::resized(lease, resize_id, resize.at_ms))
        .returning(NoticeRow::as_returning())
        .get_result(conn)?;
    Ok(load_notices(conn, vec![row])?.pop())
}

/// Moves a lease's heartbeat deadline. Returns `false` when no lease has `id`.
///
/// Heartbeats are not recorded in the audit trail; they would drown out the transitions.
///
/// # Errors
///
/// Returns an error when the database write fails.
pub fn renew_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    expires_at_ms: i64,
) -> anyhow::Result<bool> {
    let updated = diesel::update(leases::table.find(id.0))
        .set(leases::expires_at_ms.eq(expires_at_ms))
        .execute(conn)?;
    Ok(updated == 1)
}

/// Moves the heartbeat deadline of a lease that a restarted daemon tracks again, and records
/// the restart in its audit trail. Returns `false` when no lease has `id`.
///
/// # Errors
///
/// Returns an error when the database write fails; nothing is changed in that case.
pub fn restore_lease(
    conn: &mut SqliteConnection,
    id: LeaseId,
    expires_at_ms: i64,
    at_ms: i64,
) -> anyhow::Result<bool> {
    conn.transaction(|conn| {
        let Some(current) = get_lease(conn, id)? else {
            return Ok(false);
        };
        renew_lease(conn, id, expires_at_ms)?;
        append_event(
            conn,
            id,
            at_ms,
            Some(current.state),
            current.state,
            "restored after a daemon restart",
        )?;
        Ok(true)
    })
}

/// Stores `call` as the tool call the automatic lease `id` is for: its background task once the
/// call reported one, or the call that took the lease over. Returns `false` when no lease has
/// `id`.
///
/// # Errors
///
/// Returns an error when the database write fails.
pub fn set_automatic_call(
    conn: &mut SqliteConnection,
    id: LeaseId,
    call: &AutomaticCall,
) -> anyhow::Result<bool> {
    let updated = diesel::update(leases::table.find(id.0))
        .set((
            leases::auto_tool_use_id.eq(&call.tool_use_id),
            leases::auto_task_id.eq(call.background_task_id.as_deref()),
            leases::auto_agent_id.eq(call.agent_id.as_deref()),
        ))
        .execute(conn)?;
    Ok(updated == 1)
}

/// Stores `bindings` as every command lease `id` covers, replacing those stored before.
/// Returns `false` when no lease has `id`.
///
/// Bindings are not recorded in the audit trail; a lease held around several commands is
/// bound to each.
///
/// # Errors
///
/// Returns an error when a value does not fit its column or the database write fails; nothing
/// is changed in that case.
pub fn set_bindings(
    conn: &mut SqliteConnection,
    id: LeaseId,
    bindings: &[LeaseBinding],
) -> anyhow::Result<bool> {
    conn.transaction(|conn| {
        let exists = leases::table
            .find(id.0)
            .select(leases::id)
            .first::<i64>(conn)
            .optional()?
            .is_some();
        if !exists {
            return Ok(false);
        }
        diesel::delete(lease_bindings::table.filter(lease_bindings::lease_id.eq(id.0)))
            .execute(conn)?;
        let rows = bindings
            .iter()
            .map(|binding| NewBindingRow::new(id, binding))
            .collect::<anyhow::Result<Vec<_>>>()?;
        if !rows.is_empty() {
            diesel::insert_into(lease_bindings::table)
                .values(&rows)
                .execute(conn)?;
        }
        Ok(true)
    })
}

/// Fills in the stored bindings of each of `leases`, oldest report first.
fn add_bindings(conn: &mut SqliteConnection, leases: &mut [Lease]) -> anyhow::Result<()> {
    let ids: Vec<i64> = leases.iter().map(|lease| lease.id.0).collect();
    let mut stored: HashMap<i64, Vec<LeaseBinding>> = HashMap::new();
    for batch in ids.chunks(ID_BATCH) {
        let rows = lease_bindings::table
            .filter(lease_bindings::lease_id.eq_any(batch))
            .order((
                lease_bindings::bound_at_ms.asc(),
                lease_bindings::tool_use_id.asc(),
            ))
            .select(BindingRow::as_select())
            .load(conn)?;
        for row in rows {
            let lease_id = row.lease_id;
            stored
                .entry(lease_id)
                .or_default()
                .push(LeaseBinding::try_from(row)?);
        }
    }
    for lease in leases {
        lease.bindings = stored.remove(&lease.id.0).unwrap_or_default();
    }
    Ok(())
}

/// Fills in the stored resizes of each of `leases`, oldest first.
fn add_resizes(conn: &mut SqliteConnection, leases: &mut [Lease]) -> anyhow::Result<()> {
    let ids: Vec<i64> = leases.iter().map(|lease| lease.id.0).collect();
    let mut stored: HashMap<i64, Vec<LeaseResize>> = HashMap::new();
    for batch in ids.chunks(ID_BATCH) {
        let rows = lease_resizes::table
            .filter(lease_resizes::lease_id.eq_any(batch))
            .order(lease_resizes::id.asc())
            .select(ResizeRow::as_select())
            .load(conn)?;
        for row in rows {
            let lease_id = row.lease_id;
            stored
                .entry(lease_id)
                .or_default()
                .push(LeaseResize::try_from(row)?);
        }
    }
    for lease in leases {
        lease.resizes = stored.remove(&lease.id.0).unwrap_or_default();
    }
    Ok(())
}

/// The stored resizes with the IDs `ids`, by ID.
fn resizes_by_id(
    conn: &mut SqliteConnection,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, LeaseResize>> {
    let mut stored = HashMap::with_capacity(ids.len());
    for batch in ids.chunks(ID_BATCH) {
        let rows = lease_resizes::table
            .filter(lease_resizes::id.eq_any(batch))
            .select(ResizeRow::as_select())
            .load(conn)?;
        for row in rows {
            stored.insert(row.id, LeaseResize::try_from(row)?);
        }
    }
    Ok(stored)
}

/// Kills and removals `session` has not been told about yet, oldest first, for clients that
/// know only these two kinds.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn undelivered_notices(
    conn: &mut SqliteConnection,
    session: &SessionKey,
) -> anyhow::Result<Vec<Notice>> {
    let rows = notices::table
        .filter(notices::session_id.eq(session.0.as_str()))
        .filter(notices::kind.eq_any(lease_end_kinds()))
        .filter(notices::delivered_at_ms.is_null())
        .order(notices::id.asc())
        .select(NoticeRow::as_select())
        .load(conn)?;
    Ok(lease_notices(load_notices(conn, rows)?))
}

/// Notices of every kind `session` has not been told about yet, oldest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn undelivered_session_notices(
    conn: &mut SqliteConnection,
    session: &SessionKey,
) -> anyhow::Result<Vec<SessionNotice>> {
    let rows = notices::table
        .filter(notices::session_id.eq(session.0.as_str()))
        .filter(notices::delivered_at_ms.is_null())
        .order(notices::id.asc())
        .select(NoticeRow::as_select())
        .load(conn)?;
    load_notices(conn, rows)
}

/// The newest unleased-load notice of `session`, delivered or not, or `None` when it has none.
///
/// # Errors
///
/// Returns an error when the query fails or the row holds values the shared types reject.
pub fn latest_unleased_notice(
    conn: &mut SqliteConnection,
    session: &SessionKey,
) -> anyhow::Result<Option<SessionNotice>> {
    let rows = notices::table
        .filter(notices::session_id.eq(session.0.as_str()))
        .filter(notices::kind.eq(NoticeKind::UnleasedLoad.as_str()))
        .order((notices::at_ms.desc(), notices::id.desc()))
        .limit(1)
        .select(NoticeRow::as_select())
        .load(conn)?;
    Ok(load_notices(conn, rows)?.pop())
}

/// Up to `limit` kills and removals of any session, delivered or not, newest end first, for
/// clients that know only these two kinds.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn recent_notices(conn: &mut SqliteConnection, limit: u32) -> anyhow::Result<Vec<Notice>> {
    let rows = notices::table
        .filter(notices::kind.eq_any(lease_end_kinds()))
        .order((notices::at_ms.desc(), notices::id.desc()))
        .limit(i64::from(limit))
        .select(NoticeRow::as_select())
        .load(conn)?;
    Ok(lease_notices(load_notices(conn, rows)?))
}

/// Up to `limit` notices of every kind and session, delivered or not, newest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn recent_session_notices(
    conn: &mut SqliteConnection,
    limit: u32,
) -> anyhow::Result<Vec<SessionNotice>> {
    let rows = notices::table
        .order((notices::at_ms.desc(), notices::id.desc()))
        .limit(i64::from(limit))
        .select(NoticeRow::as_select())
        .load(conn)?;
    load_notices(conn, rows)
}

/// The notice with `id`, or `None` when none is stored.
///
/// # Errors
///
/// Returns an error when the query fails or the row holds values the shared types reject.
pub fn get_session_notice(
    conn: &mut SqliteConnection,
    id: NoticeId,
) -> anyhow::Result<Option<SessionNotice>> {
    let rows = notices::table
        .find(id.0)
        .select(NoticeRow::as_select())
        .load(conn)?;
    Ok(load_notices(conn, rows)?.pop())
}

/// Stores a notice that `session` ran heavy work with no active lease, raised at `at_ms`.
///
/// # Errors
///
/// Returns an error when the database write fails.
pub fn add_unleased_notice(
    conn: &mut SqliteConnection,
    session: &SessionKey,
    at_ms: i64,
    load: &UnleasedLoad,
) -> anyhow::Result<SessionNotice> {
    let row = diesel::insert_into(notices::table)
        .values(NewNoticeRow::unleased(session, at_ms, load))
        .returning(NoticeRow::as_returning())
        .get_result(conn)?;
    row.into_notice(None, None)
}

/// Leases that ended at `since_ms` or later, newest end first, at most `limit`, each with the
/// reason of its last recorded transition (empty when none was recorded).
///
/// # Errors
///
/// Returns an error when the database cannot be read or a stored lease is malformed.
pub fn recently_ended(
    conn: &mut SqliteConnection,
    since_ms: i64,
    limit: u32,
) -> anyhow::Result<Vec<EndedLease>> {
    let ended: Vec<Lease> = leases::table
        .filter(leases::ended_at_ms.ge(since_ms))
        .filter(leases::end_cause.is_not_null())
        .order((leases::ended_at_ms.desc(), leases::id.desc()))
        .limit(i64::from(limit))
        .select(LeaseRow::as_select())
        .load(conn)?
        .into_iter()
        .map(Lease::try_from)
        .collect::<anyhow::Result<_>>()?;
    let ids: Vec<i64> = ended.iter().map(|lease| lease.id.0).collect();
    // Oldest event first, so the last one written for a lease wins.
    let mut reasons: HashMap<i64, String> = lease_events::table
        .filter(lease_events::lease_id.eq_any(&ids))
        .order(lease_events::id.asc())
        .select((lease_events::lease_id, lease_events::reason))
        .load::<(i64, String)>(conn)?
        .into_iter()
        .collect();
    ended
        .into_iter()
        .map(|lease| {
            let (Some(cause), Some(ended_at_ms)) = (lease.end_cause, lease.ended_at_ms) else {
                bail!("lease {} has an end time but no cause", lease.id.0);
            };
            Ok(EndedLease {
                lease_id: lease.id,
                session: lease.holder.session,
                command: lease.label,
                cause,
                reason: reasons.remove(&lease.id.0).unwrap_or_default(),
                granted_at_ms: lease.granted_at_ms,
                ended_at_ms,
            })
        })
        .collect()
}

/// Records that the holder's session was told at `at_ms` about the kill or removal of lease
/// `id`. Returns `false` when the lease has no notice or it was already delivered, which keeps
/// the first delivery time.
///
/// # Errors
///
/// Returns an error when the database write fails.
pub fn mark_notice_delivered(
    conn: &mut SqliteConnection,
    id: LeaseId,
    at_ms: i64,
) -> anyhow::Result<bool> {
    let updated = diesel::update(
        notices::table
            .filter(notices::lease_id.eq(id.0))
            .filter(notices::kind.eq_any(lease_end_kinds()))
            .filter(notices::delivered_at_ms.is_null()),
    )
    .set(notices::delivered_at_ms.eq(at_ms))
    .execute(conn)?;
    Ok(updated == 1)
}

/// Records that the session was told at `at_ms` about notice `id`. Returns `false` when no
/// notice has `id` or it was already delivered, which keeps the first delivery time.
///
/// # Errors
///
/// Returns an error when the database write fails.
pub fn mark_session_notice_delivered(
    conn: &mut SqliteConnection,
    id: NoticeId,
    at_ms: i64,
) -> anyhow::Result<bool> {
    let updated = diesel::update(
        notices::table
            .find(id.0)
            .filter(notices::delivered_at_ms.is_null()),
    )
    .set(notices::delivered_at_ms.eq(at_ms))
    .execute(conn)?;
    Ok(updated == 1)
}

fn lease_end_kinds() -> Vec<&'static str> {
    NoticeKind::ALL
        .into_iter()
        .filter(|kind| kind.end_cause().is_some())
        .map(NoticeKind::as_str)
        .collect()
}

fn lease_notices(notices: Vec<SessionNotice>) -> Vec<Notice> {
    notices
        .iter()
        .filter_map(SessionNotice::as_lease_notice)
        .collect()
}

/// The notices of `rows`, each kill or removal with its lease's label and newest tool call.
fn load_notices(
    conn: &mut SqliteConnection,
    rows: Vec<NoticeRow>,
) -> anyhow::Result<Vec<SessionNotice>> {
    let ids: Vec<i64> = rows.iter().filter_map(|row| row.lease_id).collect();
    let mut ended = Vec::with_capacity(ids.len());
    for batch in ids.chunks(ID_BATCH) {
        let stored: Vec<LeaseRow> = leases::table
            .filter(leases::id.eq_any(batch))
            .select(LeaseRow::as_select())
            .load(conn)?;
        for row in stored {
            ended.push(Lease::try_from(row)?);
        }
    }
    add_bindings(conn, &mut ended)?;
    let by_id: HashMap<i64, NoticeLease> = ended
        .into_iter()
        .map(|lease| {
            let tool_use_id = lease
                .bindings
                .into_iter()
                .rfind(|binding| !binding.guard)
                .map(|binding| binding.tool_use_id);
            let notice_lease = NoticeLease {
                lease_id: lease.id,
                command: lease.label,
                tool_use_id,
            };
            (lease.id.0, notice_lease)
        })
        .collect();
    let resize_ids: Vec<i64> = rows.iter().filter_map(|row| row.resize_id).collect();
    let mut resizes = resizes_by_id(conn, &resize_ids)?;
    rows.into_iter()
        .map(|row| {
            // Several resized notices may name one lease, so each takes a copy.
            let lease = row.lease_id.and_then(|id| by_id.get(&id).cloned());
            let resize = row.resize_id.and_then(|id| resizes.remove(&id));
            row.into_notice(lease, resize)
        })
        .collect()
}

/// Records that a Claude session connected at `at_ms`, unless one already had, and returns
/// when the first one did.
///
/// # Errors
///
/// Returns an error when the database write fails or the `meta` row is missing.
pub fn note_first_session(conn: &mut SqliteConnection, at_ms: i64) -> anyhow::Result<i64> {
    conn.transaction(|conn| {
        diesel::update(meta::table.filter(meta::first_session_at_ms.is_null()))
            .set(meta::first_session_at_ms.eq(at_ms))
            .execute(conn)?;
        first_session_at_ms(conn)?.context("the meta row is missing")
    })
}

/// When a Claude session first connected, or `None` before any has.
///
/// # Errors
///
/// Returns an error when the query fails.
pub fn first_session_at_ms(conn: &mut SqliteConnection) -> anyhow::Result<Option<i64>> {
    let at_ms = meta::table
        .select(meta::first_session_at_ms)
        .first::<Option<i64>>(conn)
        .optional()?;
    Ok(at_ms.flatten())
}

/// What one [`prune`] deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pruned {
    /// Ended leases, each with its audit trail and notices.
    pub leases: usize,
    /// Notices of no lease, such as unleased load, older than the leases kept.
    pub notices: usize,
    /// Job runs.
    pub job_runs: usize,
}

// SQLite limits the parameters of one statement; statements by ID go in batches below it.
const ID_BATCH: usize = 500;

/// Deletes what `retention` no longer keeps at `now_ms`: leases that ended more than
/// `lease_days` ago (job runs stay, unlinked) and notices of no lease raised before then, job
/// runs older than `history_days` except the newest `keep_runs_per_job` of each fingerprint, and
/// then the oldest runs beyond `max_job_runs`.
///
/// # Errors
///
/// Returns an error when a query fails; nothing is deleted in that case.
pub fn prune(
    conn: &mut SqliteConnection,
    retention: &RetentionConfig,
    now_ms: i64,
) -> anyhow::Result<Pruned> {
    let lease_cutoff = now_ms.saturating_sub(days_to_ms(retention.lease_days));
    let history_cutoff = now_ms.saturating_sub(days_to_ms(retention.history_days));
    let keep = i64::try_from(retention.keep_runs_per_job).unwrap_or(i64::MAX);
    let max_runs = i64::try_from(retention.max_job_runs).unwrap_or(i64::MAX);
    conn.transaction(|conn| {
        let ended = [LeaseState::Released.as_str(), LeaseState::Expired.as_str()];
        let leases = diesel::delete(
            leases::table
                .filter(leases::state.eq_any(ended))
                .filter(leases::ended_at_ms.lt(lease_cutoff)),
        )
        .execute(conn)?;
        // Kills and removals go with their lease; the other kinds age out on their own.
        let notices = diesel::delete(
            notices::table
                .filter(notices::lease_id.is_null())
                .filter(notices::at_ms.lt(lease_cutoff)),
        )
        .execute(conn)?;

        let mut job_runs = 0;
        let old_fingerprints: Vec<String> = job_runs::table
            .filter(job_runs::ended_at_ms.lt(history_cutoff))
            .select(job_runs::fingerprint)
            .distinct()
            .load(conn)?;
        for fingerprint in old_fingerprints {
            let kept: Vec<i64> = job_runs::table
                .filter(job_runs::fingerprint.eq(&fingerprint))
                .order((job_runs::ended_at_ms.desc(), job_runs::id.desc()))
                .limit(keep)
                .select(job_runs::id)
                .load(conn)?;
            job_runs += diesel::delete(
                job_runs::table
                    .filter(job_runs::fingerprint.eq(&fingerprint))
                    .filter(job_runs::ended_at_ms.lt(history_cutoff))
                    .filter(job_runs::id.ne_all(kept)),
            )
            .execute(conn)?;
        }

        let beyond_cap: Vec<i64> = job_runs::table
            .order((job_runs::ended_at_ms.desc(), job_runs::id.desc()))
            .offset(max_runs)
            .limit(i64::MAX)
            .select(job_runs::id)
            .load(conn)?;
        for batch in beyond_cap.chunks(ID_BATCH) {
            job_runs +=
                diesel::delete(job_runs::table.filter(job_runs::id.eq_any(batch))).execute(conn)?;
        }
        Ok(Pruned {
            leases,
            notices,
            job_runs,
        })
    })
}

fn days_to_ms(days: u64) -> i64 {
    i64::try_from(days.saturating_mul(86_400_000)).unwrap_or(i64::MAX)
}

/// Returns the audit trail of a lease, oldest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds an unknown state.
pub fn lease_events(conn: &mut SqliteConnection, id: LeaseId) -> anyhow::Result<Vec<LeaseEvent>> {
    lease_events::table
        .filter(lease_events::lease_id.eq(id.0))
        .order(lease_events::id.asc())
        .select(LeaseEventRow::as_select())
        .load(conn)?
        .into_iter()
        .map(LeaseEvent::try_from)
        .collect()
}

/// Stores a finished job.
///
/// # Errors
///
/// Returns an error when a value does not fit its column or the database write fails.
pub fn insert_job_run(conn: &mut SqliteConnection, run: &JobRun) -> anyhow::Result<()> {
    diesel::insert_into(job_runs::table)
        .values(NewJobRunRow::from_run(run)?)
        .execute(conn)?;
    Ok(())
}

/// Returns up to `limit` runs with `fingerprint`, newest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn recent_job_runs(
    conn: &mut SqliteConnection,
    fingerprint: &str,
    limit: u32,
) -> anyhow::Result<Vec<JobRun>> {
    job_runs::table
        .filter(job_runs::fingerprint.eq(fingerprint))
        .order((job_runs::started_at_ms.desc(), job_runs::id.desc()))
        .limit(i64::from(limit))
        .select(JobRunRow::as_select())
        .load(conn)?
        .into_iter()
        .map(JobRun::try_from)
        .collect()
}

/// Returns up to `limit` runs of any fingerprint, newest first.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn latest_job_runs(conn: &mut SqliteConnection, limit: u32) -> anyhow::Result<Vec<JobRun>> {
    job_runs::table
        .order((job_runs::ended_at_ms.desc(), job_runs::id.desc()))
        .limit(i64::from(limit))
        .select(JobRunRow::as_select())
        .load(conn)?
        .into_iter()
        .map(JobRun::try_from)
        .collect()
}

/// Up to `limit` finished runs of any job, newest end first, as the flyout lists them. Each
/// carries `stats` of up to `scan` of its job's runs, read once per job.
///
/// # Errors
///
/// Returns an error when the query fails or a row holds values the shared types reject.
pub fn recent_runs(
    conn: &mut SqliteConnection,
    limit: u32,
    scan: u32,
    stats: impl Fn(&[JobRun]) -> Option<RunStats>,
) -> anyhow::Result<Vec<RecentRun>> {
    let mut by_job: HashMap<String, Option<RunStats>> = HashMap::new();
    let mut recent = Vec::new();
    for run in latest_job_runs(conn, limit)? {
        let job_stats = match by_job.get(&run.fingerprint) {
            Some(known) => *known,
            None => {
                let computed = stats(&recent_job_runs(conn, &run.fingerprint, scan)?);
                by_job.insert(run.fingerprint.clone(), computed);
                computed
            }
        };
        recent.push(RecentRun {
            stats: job_stats,
            ..RecentRun::from(run)
        });
    }
    Ok(recent)
}

fn append_event(
    conn: &mut SqliteConnection,
    lease_id: LeaseId,
    at_ms: i64,
    from_state: Option<LeaseState>,
    to_state: LeaseState,
    reason: &str,
) -> QueryResult<()> {
    diesel::insert_into(lease_events::table)
        .values(NewLeaseEventRow::new(
            lease_id, at_ms, from_state, to_state, reason,
        ))
        .execute(conn)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use allot_shared::{
        types::{BoundProcess, BusyUsage, NoiseReport, ResizeCause, ResourceUsage},
        ui::JobProcess,
    };
    use diesel::sql_query;

    use super::*;
    use crate::db::test_support::{memory_conn, sample_draft};

    fn sample_run(fingerprint: &str, started_at_ms: i64, noise: Option<NoiseReport>) -> JobRun {
        let usage = |cores, ram_mb| ResourceUsage {
            cores,
            ram_mb,
            gpu_pct: 0.0,
            vram_mb: 0,
        };
        JobRun {
            lease_id: None,
            session: None,
            end_cause: None,
            fingerprint: fingerprint.into(),
            command: "cargo build --release".into(),
            cwd: r"E:\work\app".into(),
            declared: sample_draft("s1", 0).profile,
            peak: usage(7.5, 3900),
            lease_peak_ram_mb: Some(3_400),
            avg: usage(5.25, 2800),
            busy: Some(BusyUsage {
                cores: 6.5,
                gpu_pct: 0.0,
            }),
            started_at_ms,
            ended_at_ms: started_at_ms + 95_000,
            noise,
            overlapped: false,
            ram_shrunk: false,
        }
    }

    #[test]
    fn test_insert_lease_stores_queued_lease_with_creation_event() {
        let mut conn = memory_conn();
        let draft = sample_draft("s1", 1_000);
        let lease = insert_lease(&mut conn, &draft).unwrap();

        assert_eq!(lease.state, LeaseState::Queued);
        assert_eq!(lease.holder, draft.holder);
        assert_eq!(lease.class, draft.class);
        assert_eq!(lease.profile, draft.profile);
        assert_eq!(lease.asked_cores, Some(draft.profile.cores));
        assert_eq!(lease.asked_ram_mb, Some(draft.profile.ram_mb));
        assert_eq!(lease.min_cores, Some(draft.min_cores));
        assert_eq!(lease.declared_cores, None);
        assert_eq!(lease.cwd, draft.cwd);
        assert_eq!(lease.granted_at_ms, None);
        assert_eq!(get_lease(&mut conn, lease.id).unwrap(), Some(lease.clone()));
        assert_eq!(
            lease_events(&mut conn, lease.id).unwrap(),
            vec![LeaseEvent {
                lease_id: lease.id,
                at_ms: 1_000,
                from_state: None,
                to_state: LeaseState::Queued,
                reason: "requested".into(),
            }]
        );
    }

    #[test]
    fn test_insert_lease_keeps_the_cores_declared_before_lowering() {
        let mut conn = memory_conn();
        let draft = LeaseDraft {
            declared_cores: Some(8.0),
            ..sample_draft("s1", 1_000)
        };
        let lease = insert_lease(&mut conn, &draft).unwrap();
        assert_eq!(lease.declared_cores, Some(8.0));
        assert_eq!(get_lease(&mut conn, lease.id).unwrap(), Some(lease));
    }

    #[test]
    fn test_latest_cwd_skips_leases_without_one_and_other_sessions() {
        let mut conn = memory_conn();
        let session = sample_draft("s1", 0).holder.session;
        assert_eq!(latest_cwd(&mut conn, &session).unwrap(), None);

        let older = LeaseDraft {
            cwd: r"E:\work\old".into(),
            ..sample_draft("s1", 1_000)
        };
        let newer = LeaseDraft {
            cwd: r"E:\work\new".into(),
            ..sample_draft("s1", 2_000)
        };
        let without = LeaseDraft {
            cwd: String::new(),
            ..sample_draft("s1", 3_000)
        };
        let other = LeaseDraft {
            cwd: r"E:\work\other".into(),
            ..sample_draft("s2", 4_000)
        };
        for draft in [older, newer, without, other] {
            insert_lease(&mut conn, &draft).unwrap();
        }
        assert_eq!(
            latest_cwd(&mut conn, &session).unwrap().as_deref(),
            Some(r"E:\work\new")
        );
    }

    #[test]
    fn test_get_lease_unknown_id_is_none() {
        let mut conn = memory_conn();
        assert_eq!(get_lease(&mut conn, LeaseId(404)).unwrap(), None);
    }

    #[test]
    fn test_transition_lease_sets_timestamps_and_records_each_step() {
        let mut conn = memory_conn();
        let id = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;

        let active = transition_lease(&mut conn, id, LeaseState::Active, 2_000, "granted")
            .unwrap()
            .unwrap();
        assert_eq!(active.state, LeaseState::Active);
        assert_eq!(active.granted_at_ms, Some(2_000));
        assert_eq!(active.ended_at_ms, None);

        let released = transition_lease(&mut conn, id, LeaseState::Released, 9_000, "released")
            .unwrap()
            .unwrap();
        assert_eq!(released.granted_at_ms, Some(2_000));
        assert_eq!(released.ended_at_ms, Some(9_000));
        assert_eq!(get_lease(&mut conn, id).unwrap(), Some(released));

        let steps: Vec<_> = lease_events(&mut conn, id)
            .unwrap()
            .into_iter()
            .map(|event| (event.from_state, event.to_state, event.at_ms))
            .collect();
        assert_eq!(
            steps,
            [
                (None, LeaseState::Queued, 1_000),
                (Some(LeaseState::Queued), LeaseState::Active, 2_000),
                (Some(LeaseState::Active), LeaseState::Released, 9_000),
            ]
        );
    }

    #[test]
    fn test_transition_lease_unknown_id_is_none_and_records_nothing() {
        let mut conn = memory_conn();
        let result = transition_lease(&mut conn, LeaseId(404), LeaseState::Expired, 1, "reaped");
        assert_eq!(result.unwrap(), None);
        assert!(lease_events(&mut conn, LeaseId(404)).unwrap().is_empty());
    }

    #[test]
    fn test_list_leases_filters_by_session_and_state_oldest_first() {
        let mut conn = memory_conn();
        let first = insert_lease(&mut conn, &sample_draft("s1", 1_000)).unwrap();
        let other = insert_lease(&mut conn, &sample_draft("s2", 2_000)).unwrap();
        let second = insert_lease(&mut conn, &sample_draft("s1", 3_000)).unwrap();
        transition_lease(&mut conn, second.id, LeaseState::Active, 3_500, "granted").unwrap();

        let ids = |query: LeaseQuery, conn: &mut SqliteConnection| -> Vec<LeaseId> {
            list_leases(conn, &query)
                .unwrap()
                .into_iter()
                .map(|lease| lease.id)
                .collect()
        };
        let session = Some(SessionKey("s1".into()));
        assert_eq!(
            ids(LeaseQuery::default(), &mut conn),
            [first.id, other.id, second.id]
        );
        assert_eq!(
            ids(
                LeaseQuery {
                    session: session.clone(),
                    state: None
                },
                &mut conn
            ),
            [first.id, second.id]
        );
        assert_eq!(
            ids(
                LeaseQuery {
                    session,
                    state: Some(LeaseState::Queued)
                },
                &mut conn
            ),
            [first.id]
        );
        assert_eq!(
            ids(
                LeaseQuery {
                    session: None,
                    state: Some(LeaseState::Active)
                },
                &mut conn
            ),
            [second.id]
        );
    }

    #[test]
    fn test_renew_lease_moves_expiry_and_reports_unknown_id() {
        let mut conn = memory_conn();
        let id = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        assert!(renew_lease(&mut conn, id, 99_000).unwrap());
        assert_eq!(
            get_lease(&mut conn, id).unwrap().unwrap().expires_at_ms,
            99_000
        );
        assert!(!renew_lease(&mut conn, LeaseId(404), 99_000).unwrap());
        assert_eq!(lease_events(&mut conn, id).unwrap().len(), 1);
    }

    #[test]
    fn test_restore_lease_moves_expiry_and_records_the_restart() {
        let mut conn = memory_conn();
        let id = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        transition_lease(&mut conn, id, LeaseState::Active, 2_000, "granted").unwrap();
        assert!(restore_lease(&mut conn, id, 99_000, 50_000).unwrap());
        assert!(!restore_lease(&mut conn, LeaseId(404), 99_000, 50_000).unwrap());

        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(
            (lease.state, lease.expires_at_ms),
            (LeaseState::Active, 99_000)
        );
        let last = lease_events(&mut conn, id).unwrap().pop().unwrap();
        assert_eq!(
            (last.from_state, last.to_state, last.at_ms),
            (Some(LeaseState::Active), LeaseState::Active, 50_000)
        );
        assert_eq!(last.reason, "restored after a daemon restart");
    }

    const DAY_MS: i64 = 86_400_000;

    fn retention(keep_runs_per_job: u64, max_job_runs: u64) -> RetentionConfig {
        RetentionConfig {
            lease_days: 30,
            history_days: 90,
            keep_runs_per_job,
            max_job_runs,
        }
    }

    fn ended_lease(conn: &mut SqliteConnection, to_state: LeaseState, ended_at_ms: i64) -> LeaseId {
        let id = insert_lease(conn, &sample_draft("s1", ended_at_ms - 1))
            .unwrap()
            .id;
        transition_lease(conn, id, to_state, ended_at_ms, "ended").unwrap();
        id
    }

    fn run_starts(conn: &mut SqliteConnection, fingerprint: &str) -> Vec<i64> {
        recent_job_runs(conn, fingerprint, 100)
            .unwrap()
            .into_iter()
            .map(|run| run.started_at_ms)
            .collect()
    }

    #[test]
    fn test_prune_deletes_only_leases_that_ended_before_the_cutoff() {
        let mut conn = memory_conn();
        let now = 100 * DAY_MS;
        let old = ended_lease(&mut conn, LeaseState::Released, now - 31 * DAY_MS);
        let old_expired = ended_lease(&mut conn, LeaseState::Expired, now - 40 * DAY_MS);
        let recent = ended_lease(&mut conn, LeaseState::Released, now - 29 * DAY_MS);
        let queued = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        let run = JobRun {
            lease_id: Some(old),
            ..sample_run("f", now - DAY_MS, None)
        };
        insert_job_run(&mut conn, &run).unwrap();

        let pruned = prune(&mut conn, &retention(20, 5_000), now).unwrap();
        assert_eq!(
            pruned,
            Pruned {
                leases: 2,
                notices: 0,
                job_runs: 0
            }
        );
        for gone in [old, old_expired] {
            assert_eq!(get_lease(&mut conn, gone).unwrap(), None);
            assert!(lease_events(&mut conn, gone).unwrap().is_empty());
        }
        for kept in [recent, queued] {
            assert!(get_lease(&mut conn, kept).unwrap().is_some());
        }
        // The run outlives its lease, unlinked.
        let stored = recent_job_runs(&mut conn, "f", 1).unwrap();
        assert_eq!(stored[0].lease_id, None);
    }

    #[test]
    fn test_prune_keeps_the_newest_runs_of_each_job_past_the_history_cutoff() {
        let mut conn = memory_conn();
        let now = 1_000 * DAY_MS;
        let old = |days: i64| now - days * DAY_MS - 95_000;
        for start in [old(200), old(150), old(120), old(10)] {
            insert_job_run(&mut conn, &sample_run("busy", start, None)).unwrap();
        }
        for start in [old(300), old(250)] {
            insert_job_run(&mut conn, &sample_run("rare", start, None)).unwrap();
        }

        let pruned = prune(&mut conn, &retention(2, 5_000), now).unwrap();
        assert_eq!(pruned.job_runs, 2);
        assert_eq!(run_starts(&mut conn, "busy"), [old(10), old(120)]);
        assert_eq!(run_starts(&mut conn, "rare"), [old(250), old(300)]);
    }

    #[test]
    fn test_prune_caps_the_job_runs_whatever_their_job() {
        let mut conn = memory_conn();
        let now = 10 * DAY_MS;
        for (fingerprint, start) in [("a", 1_000), ("b", 2_000), ("a", 3_000), ("c", 4_000)] {
            insert_job_run(&mut conn, &sample_run(fingerprint, start, None)).unwrap();
        }
        let pruned = prune(&mut conn, &retention(1, 2), now).unwrap();
        assert_eq!(pruned.job_runs, 2);
        let left: Vec<String> = latest_job_runs(&mut conn, 10)
            .unwrap()
            .into_iter()
            .map(|run| run.fingerprint)
            .collect();
        assert_eq!(left, ["c", "a"]);
    }

    #[test]
    fn test_job_runs_round_trip_newest_first_within_limit() {
        let mut conn = memory_conn();
        let noise = NoiseReport {
            avg_cpu_pct: 1.5,
            peak_cpu_pct: 6.0,
            avg_gpu_pct: 0.0,
            peak_gpu_pct: 2.25,
            quiet_at_start: true,
        };
        let old = sample_run("cargo build|app", 1_000, None);
        let mid = sample_run("cargo build|app", 2_000, Some(noise));
        let new = sample_run("cargo build|app", 3_000, None);
        for run in [&old, &mid, &new, &sample_run("pnpm test|web", 4_000, None)] {
            insert_job_run(&mut conn, run).unwrap();
        }

        assert_eq!(
            recent_job_runs(&mut conn, "cargo build|app", 2).unwrap(),
            [new, mid]
        );
        assert_eq!(
            recent_job_runs(&mut conn, "cargo build|app", 10)
                .unwrap()
                .len(),
            3
        );
        assert!(
            recent_job_runs(&mut conn, "unknown", 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_shrink_lease_lowers_cores_and_ram_and_keeps_what_was_asked() {
        let mut conn = memory_conn();
        let draft = LeaseDraft {
            min_ram_mb: Some(1_024),
            ..sample_draft("s1", 1_000)
        };
        let id = insert_lease(&mut conn, &draft).unwrap().id;
        let granted = JobProfile {
            cores: 5.5,
            ram_mb: 2_048,
            ..draft.profile
        };
        assert!(shrink_lease(&mut conn, id, &granted).unwrap());
        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.profile, granted);
        assert_eq!(lease.asked_profile(), draft.profile);
        assert!(!shrink_lease(&mut conn, LeaseId(404), &granted).unwrap());
    }

    #[test]
    fn test_job_run_keeps_that_it_started_short_of_ram() {
        let mut conn = memory_conn();
        let run = JobRun {
            ram_shrunk: true,
            ..sample_run("f", 1_000, None)
        };
        insert_job_run(&mut conn, &run).unwrap();
        insert_job_run(&mut conn, &sample_run("f", 2_000, None)).unwrap();
        let shrunk: Vec<bool> = latest_job_runs(&mut conn, 2)
            .unwrap()
            .iter()
            .map(|run| run.ram_shrunk)
            .collect();
        assert_eq!(shrunk, [false, true]);
    }

    #[test]
    fn test_latest_job_runs_spans_fingerprints_newest_first() {
        let mut conn = memory_conn();
        let overlapped = JobRun {
            overlapped: true,
            ..sample_run("pnpm test|web", 5_000, None)
        };
        for run in [
            &sample_run("a", 1_000, None),
            &overlapped,
            &sample_run("b", 3_000, None),
        ] {
            insert_job_run(&mut conn, run).unwrap();
        }
        let fingerprints: Vec<(String, bool)> = latest_job_runs(&mut conn, 2)
            .unwrap()
            .into_iter()
            .map(|run| (run.fingerprint, run.overlapped))
            .collect();
        assert_eq!(
            fingerprints,
            [("pnpm test|web".to_owned(), true), ("b".to_owned(), false)]
        );
    }

    #[test]
    fn test_job_run_links_to_its_lease() {
        let mut conn = memory_conn();
        let lease_id = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        let run = JobRun {
            lease_id: Some(lease_id),
            ..sample_run("f", 1_000, None)
        };
        insert_job_run(&mut conn, &run).unwrap();
        assert_eq!(recent_job_runs(&mut conn, "f", 1).unwrap(), [run]);
    }

    #[test]
    fn test_job_run_without_busy_load_reads_back_as_none() {
        let mut conn = memory_conn();
        let older = JobRun {
            busy: None,
            ..sample_run("f", 1_000, None)
        };
        insert_job_run(&mut conn, &older).unwrap();
        assert_eq!(recent_job_runs(&mut conn, "f", 1).unwrap(), [older]);

        sql_query("UPDATE job_runs SET busy_cores = 1.5")
            .execute(&mut conn)
            .unwrap();
        let error = recent_job_runs(&mut conn, "f", 1).unwrap_err();
        assert!(format!("{error:#}").contains("busy columns"), "{error:#}");
    }

    #[test]
    fn test_job_run_unknown_lease_is_rejected_by_foreign_key() {
        let mut conn = memory_conn();
        let run = JobRun {
            lease_id: Some(LeaseId(404)),
            ..sample_run("f", 1_000, None)
        };
        assert!(insert_job_run(&mut conn, &run).is_err());
    }

    #[test]
    fn test_lease_state_check_constraint_rejects_unknown_name() {
        let mut conn = memory_conn();
        insert_lease(&mut conn, &sample_draft("s1", 1_000)).unwrap();
        let result = sql_query("UPDATE leases SET state = 'paused'").execute(&mut conn);
        assert!(result.is_err());
    }

    fn active_lease(conn: &mut SqliteConnection, session: &str) -> LeaseId {
        let id = insert_lease(conn, &sample_draft(session, 1_000))
            .unwrap()
            .id;
        transition_lease(conn, id, LeaseState::Active, 2_000, "granted").unwrap();
        id
    }

    fn notice_ids(notices: Vec<Notice>) -> Vec<LeaseId> {
        notices.into_iter().map(|notice| notice.lease_id).collect()
    }

    #[test]
    fn test_transition_lease_into_an_ended_state_records_the_matching_cause() {
        let mut conn = memory_conn();
        let active = active_lease(&mut conn, "s1");
        assert_eq!(
            get_lease(&mut conn, active).unwrap().unwrap().end_cause,
            None
        );
        let released = transition_lease(&mut conn, active, LeaseState::Released, 3_000, "done");
        assert_eq!(
            released.unwrap().unwrap().end_cause,
            Some(EndCause::Released)
        );

        let queued = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        let expired = transition_lease(&mut conn, queued, LeaseState::Expired, 3_000, "reaped");
        assert_eq!(expired.unwrap().unwrap().end_cause, Some(EndCause::Expired));
    }

    #[test]
    fn test_end_lease_kill_and_removal_end_expired_with_their_cause() {
        let mut conn = memory_conn();
        let active = active_lease(&mut conn, "s1");
        let killed = end_lease(
            &mut conn,
            active,
            EndCause::Killed,
            5_000,
            "killed by the user",
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (killed.state, killed.end_cause, killed.ended_at_ms),
            (LeaseState::Expired, Some(EndCause::Killed), Some(5_000))
        );
        let last = lease_events(&mut conn, active).unwrap().pop().unwrap();
        assert_eq!(
            (last.from_state, last.to_state, last.reason.as_str()),
            (
                Some(LeaseState::Active),
                LeaseState::Expired,
                "killed by the user"
            )
        );

        let queued = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        let removed = end_lease(&mut conn, queued, EndCause::Removed, 6_000, "removed")
            .unwrap()
            .unwrap();
        assert_eq!(
            (removed.state, removed.end_cause, removed.granted_at_ms),
            (LeaseState::Expired, Some(EndCause::Removed), None)
        );
        assert_eq!(
            end_lease(&mut conn, LeaseId(404), EndCause::Killed, 1, "x").unwrap(),
            None
        );
    }

    #[test]
    fn test_notice_is_returned_until_delivered_then_never_again() {
        let mut conn = memory_conn();
        let killed = active_lease(&mut conn, "s1");
        end_lease(&mut conn, killed, EndCause::Killed, 5_000, "killed").unwrap();
        let removed = insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        end_lease(&mut conn, removed, EndCause::Removed, 6_000, "removed").unwrap();
        let released = active_lease(&mut conn, "s1");
        transition_lease(&mut conn, released, LeaseState::Released, 7_000, "done").unwrap();
        let other = active_lease(&mut conn, "s2");
        end_lease(&mut conn, other, EndCause::Killed, 8_000, "killed").unwrap();

        let session = SessionKey("s1".into());
        let pending = undelivered_notices(&mut conn, &session).unwrap();
        assert_eq!(
            pending[0],
            Notice {
                lease_id: killed,
                session: session.clone(),
                cause: EndCause::Killed,
                command: "cargo build --release".into(),
                tool_use_id: None,
                ended_at_ms: 5_000,
                delivered_at_ms: None,
            }
        );
        assert_eq!(notice_ids(pending), [killed, removed]);

        assert!(mark_notice_delivered(&mut conn, killed, 9_000).unwrap());
        assert_eq!(
            notice_ids(undelivered_notices(&mut conn, &session).unwrap()),
            [removed]
        );
        assert!(!mark_notice_delivered(&mut conn, killed, 9_500).unwrap());
        assert!(mark_notice_delivered(&mut conn, removed, 9_600).unwrap());
        assert!(undelivered_notices(&mut conn, &session).unwrap().is_empty());

        let recent = recent_notices(&mut conn, 10).unwrap();
        assert_eq!(notice_ids(recent.clone()), [other, removed, killed]);
        assert_eq!(recent[2].delivered_at_ms, Some(9_000));
        assert_eq!(notice_ids(recent_notices(&mut conn, 1).unwrap()), [other]);
    }

    #[test]
    fn test_recently_ended_lists_ends_since_the_cutoff_with_their_reasons() {
        let mut conn = memory_conn();
        let early = active_lease(&mut conn, "s1");
        transition_lease(&mut conn, early, LeaseState::Released, 4_000, "done").unwrap();
        let released = active_lease(&mut conn, "s1");
        transition_lease(
            &mut conn,
            released,
            LeaseState::Released,
            7_000,
            "released by holder",
        )
        .unwrap();
        let idle = active_lease(&mut conn, "s2");
        transition_lease(&mut conn, idle, LeaseState::Expired, 8_000, "session idle").unwrap();
        let removed = insert_lease(&mut conn, &sample_draft("s2", 1_000))
            .unwrap()
            .id;
        end_lease(&mut conn, removed, EndCause::Removed, 9_000, "removed").unwrap();
        let _still_active = active_lease(&mut conn, "s3");

        let ended = recently_ended(&mut conn, 5_000, 10).unwrap();

        let ids: Vec<LeaseId> = ended.iter().map(|lease| lease.lease_id).collect();
        assert_eq!(ids, [removed, idle, released]);
        assert_eq!(
            ended[1],
            EndedLease {
                lease_id: idle,
                session: SessionKey("s2".into()),
                command: "cargo build --release".into(),
                cause: EndCause::Expired,
                reason: "session idle".into(),
                granted_at_ms: Some(2_000),
                ended_at_ms: 8_000,
            }
        );
        assert_eq!(ended[0].granted_at_ms, None);
        assert_eq!(ended[2].reason, "released by holder");
        assert_eq!(recently_ended(&mut conn, 5_000, 1).unwrap().len(), 1);
    }

    #[test]
    fn test_mark_notice_delivered_without_a_notice_changes_nothing() {
        let mut conn = memory_conn();
        let released = active_lease(&mut conn, "s1");
        transition_lease(&mut conn, released, LeaseState::Released, 7_000, "done").unwrap();
        let active = active_lease(&mut conn, "s1");
        for id in [released, active, LeaseId(404)] {
            assert!(!mark_notice_delivered(&mut conn, id, 9_000).unwrap());
        }
        assert!(recent_notices(&mut conn, 10).unwrap().is_empty());
    }

    fn load(cores: f32) -> UnleasedLoad {
        UnleasedLoad {
            since_ms: 3_000,
            cores,
            busiest: Some(JobProcess {
                pid: 4_120,
                name: "python.exe".into(),
                exe: Some(r"C:\Python315\python.exe".into()),
                bound: false,
            }),
        }
    }

    #[test]
    fn test_session_notices_of_every_kind_are_delivered_once_by_id() {
        let mut conn = memory_conn();
        let session = SessionKey("s1".into());
        let killed = active_lease(&mut conn, "s1");
        end_lease(&mut conn, killed, EndCause::Killed, 5_000, "killed").unwrap();
        let unleased = add_unleased_notice(&mut conn, &session, 6_000, &load(3.5)).unwrap();
        add_unleased_notice(&mut conn, &SessionKey("s2".into()), 6_500, &load(2.0)).unwrap();

        let pending = undelivered_session_notices(&mut conn, &session).unwrap();
        let kinds: Vec<NoticeKind> = pending.iter().map(|notice| notice.kind).collect();
        assert_eq!(kinds, [NoticeKind::Killed, NoticeKind::UnleasedLoad]);
        assert_eq!(pending[1], unleased);
        assert_eq!(unleased.load, Some(load(3.5)));
        assert_eq!(unleased.lease, None);
        let lease = pending[0].lease.as_ref().unwrap();
        assert_eq!(lease.lease_id, killed);
        assert_eq!(lease.command, "cargo build --release");
        assert_eq!(
            notice_ids(undelivered_notices(&mut conn, &session).unwrap()),
            [killed]
        );

        assert!(mark_session_notice_delivered(&mut conn, unleased.id, 7_000).unwrap());
        assert!(!mark_session_notice_delivered(&mut conn, unleased.id, 7_500).unwrap());
        assert!(!mark_session_notice_delivered(&mut conn, NoticeId(404), 7_500).unwrap());
        let stored = get_session_notice(&mut conn, unleased.id).unwrap().unwrap();
        assert_eq!(stored.delivered_at_ms, Some(7_000));
        assert_eq!(get_session_notice(&mut conn, NoticeId(404)).unwrap(), None);

        assert!(mark_notice_delivered(&mut conn, killed, 8_000).unwrap());
        assert!(!mark_session_notice_delivered(&mut conn, pending[0].id, 8_500).unwrap());
        assert!(
            undelivered_session_notices(&mut conn, &session)
                .unwrap()
                .is_empty()
        );

        let recent = recent_session_notices(&mut conn, 10).unwrap();
        let at: Vec<i64> = recent.iter().map(|notice| notice.at_ms).collect();
        assert_eq!(at, [6_500, 6_000, 5_000]);
        assert_eq!(recent_session_notices(&mut conn, 1).unwrap().len(), 1);
        assert_eq!(notice_ids(recent_notices(&mut conn, 10).unwrap()), [killed]);
    }

    #[test]
    fn test_latest_unleased_notice_is_the_sessions_newest_of_that_kind() {
        let mut conn = memory_conn();
        let session = SessionKey("s1".into());
        assert_eq!(latest_unleased_notice(&mut conn, &session).unwrap(), None);
        add_unleased_notice(&mut conn, &session, 6_000, &load(3.5)).unwrap();
        let newest = add_unleased_notice(&mut conn, &session, 9_000, &load(2.5)).unwrap();
        add_unleased_notice(&mut conn, &SessionKey("s2".into()), 9_500, &load(2.0)).unwrap();
        let killed = active_lease(&mut conn, "s1");
        end_lease(&mut conn, killed, EndCause::Killed, 10_000, "killed").unwrap();
        assert_eq!(
            latest_unleased_notice(&mut conn, &session).unwrap(),
            Some(newest)
        );
    }

    #[test]
    fn test_unleased_notice_without_a_busiest_process_round_trips() {
        let mut conn = memory_conn();
        let quiet = UnleasedLoad {
            busiest: None,
            ..load(2.25)
        };
        let stored =
            add_unleased_notice(&mut conn, &SessionKey("s1".into()), 6_000, &quiet).unwrap();
        assert_eq!(stored.load, Some(quiet));
    }

    #[test]
    fn test_ending_a_lease_twice_keeps_one_notice() {
        let mut conn = memory_conn();
        let killed = active_lease(&mut conn, "s1");
        end_lease(&mut conn, killed, EndCause::Killed, 5_000, "killed").unwrap();
        end_lease(&mut conn, killed, EndCause::Killed, 5_500, "killed").unwrap();
        assert_eq!(recent_session_notices(&mut conn, 10).unwrap().len(), 1);
    }

    #[test]
    fn test_prune_drops_old_unleased_notices_and_the_notices_of_pruned_leases() {
        let mut conn = memory_conn();
        let session = SessionKey("s1".into());
        let killed = active_lease(&mut conn, "s1");
        end_lease(&mut conn, killed, EndCause::Killed, 5_000, "killed").unwrap();
        add_unleased_notice(&mut conn, &session, 5_000, &load(3.0)).unwrap();
        let kept = add_unleased_notice(&mut conn, &session, 40 * 86_400_000, &load(3.0)).unwrap();

        let pruned = prune(&mut conn, &retention(20, 5_000), 45 * 86_400_000).unwrap();

        assert_eq!(pruned.leases, 1);
        assert_eq!(pruned.notices, 1);
        let left = recent_session_notices(&mut conn, 10).unwrap();
        assert_eq!(left, [kept]);
    }

    #[test]
    fn test_notice_of_an_unknown_kind_is_rejected() {
        let mut conn = memory_conn();
        add_unleased_notice(&mut conn, &SessionKey("s1".into()), 6_000, &load(3.0)).unwrap();
        sql_query("UPDATE notices SET kind = 'rescheduled'")
            .execute(&mut conn)
            .unwrap();
        let error = recent_session_notices(&mut conn, 10).unwrap_err();
        assert!(format!("{error:#}").contains("unknown value"), "{error:#}");
    }

    fn lowered(at_ms: i64, from_cores: f32, to_cores: f32) -> LeaseResize {
        LeaseResize {
            at_ms,
            from_cores,
            to_cores,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: Some(to_cores / 1.25),
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        }
    }

    #[test]
    fn test_leases_read_during_a_resize_pair_the_size_with_its_resize() {
        let dir = tempfile::TempDir::new().unwrap();
        let pool = crate::db::open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = active_lease(&mut conn, "s1");
        let mut writing = pool.get().unwrap();
        let writer = std::thread::spawn(move || {
            let mut from = get_lease(&mut writing, id).unwrap().unwrap().profile.cores;
            for step in 0..200_i64 {
                let to = if step % 2 == 0 { 3.0 } else { 6.5 };
                resize_lease(&mut writing, id, &lowered(400_000 + step, from, to)).unwrap();
                from = to;
            }
        });
        while !writer.is_finished() {
            let one = get_lease(&mut conn, id).unwrap();
            let listed = list_leases(&mut conn, &LeaseQuery::default()).unwrap();
            for lease in one.iter().chain(&listed) {
                if let Some(last) = lease.resizes.last() {
                    assert_eq!(lease.profile.cores, last.to_cores);
                }
            }
        }
        writer.join().unwrap();
    }

    #[test]
    fn test_resize_lease_stores_and_reads_back_the_ram_it_changed() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let resize = LeaseResize {
            from_ram_mb: Some(5_632),
            to_ram_mb: Some(2_048),
            measured_ram_mb: Some(900),
            ..lowered(320_000, 8.0, 3.5)
        };

        let asked_ram_mb = get_lease(&mut conn, id).unwrap().unwrap().asked_ram_mb;

        resize_lease(&mut conn, id, &resize).unwrap().unwrap();

        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.resizes, [resize]);
        assert_eq!((lease.profile.cores, lease.profile.ram_mb), (3.5, 2_048));
        assert_eq!(lease.asked_ram_mb, asked_ram_mb);
        let last = lease_events(&mut conn, id).unwrap().pop().unwrap();
        assert_eq!(
            last.reason,
            "resized from 8.0 to 3.5 cores and from 5632 to 2048 MB of RAM (measured_below)"
        );
        // A resize of cores alone keeps the RAM.
        resize_lease(&mut conn, id, &lowered(440_000, 3.5, 2.0)).unwrap();
        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!((lease.profile.cores, lease.profile.ram_mb), (2.0, 2_048));
    }

    #[test]
    fn test_resize_lease_stores_the_resize_records_it_and_raises_a_notice() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let resize = lowered(320_000, 8.0, 3.5);

        let notice = resize_lease(&mut conn, id, &resize).unwrap().unwrap();

        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.profile.cores, 3.5);
        assert_eq!(lease.asked_cores, Some(8.0));
        assert_eq!(lease.min_cores, Some(4.0));
        assert_eq!(lease.state, LeaseState::Active);
        assert_eq!(lease.resizes, [resize]);
        assert_eq!(notice.kind, NoticeKind::Resized);
        assert_eq!(notice.session, SessionKey("s1".into()));
        assert_eq!(notice.at_ms, 320_000);
        assert_eq!(notice.delivered_at_ms, None);
        assert_eq!(notice.resize, Some(resize));
        assert_eq!(notice.lease.as_ref().map(|lease| lease.lease_id), Some(id));
        assert_eq!(notice.load, None);
        assert_eq!(notice.as_lease_notice(), None);
        let last = lease_events(&mut conn, id).unwrap().pop().unwrap();
        assert_eq!(
            (
                last.at_ms,
                last.from_state,
                last.to_state,
                last.reason.as_str()
            ),
            (
                320_000,
                Some(LeaseState::Active),
                LeaseState::Active,
                "resized from 8.0 to 3.5 cores (measured_below)"
            )
        );
        let pending = undelivered_session_notices(&mut conn, &SessionKey("s1".into())).unwrap();
        assert_eq!(pending, [notice]);
        assert!(
            undelivered_notices(&mut conn, &SessionKey("s1".into()))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_resizes_of_one_lease_list_oldest_first_each_with_its_notice() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let other = active_lease(&mut conn, "s2");
        let first = lowered(320_000, 8.0, 4.0);
        let second = LeaseResize {
            at_ms: 440_000,
            from_cores: 4.0,
            to_cores: 6.0,
            cause: ResizeCause::MeasuredAbove,
            measured_cores: None,
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        };
        resize_lease(&mut conn, id, &first).unwrap();
        resize_lease(&mut conn, id, &second).unwrap();

        let leases = list_leases(&mut conn, &LeaseQuery::default()).unwrap();
        assert_eq!(leases[0].resizes, [first, second]);
        assert_eq!(leases[0].profile.cores, 6.0);
        let untouched = leases.iter().find(|lease| lease.id == other).unwrap();
        assert!(untouched.resizes.is_empty());
        let notices = recent_session_notices(&mut conn, 10).unwrap();
        let told: Vec<_> = notices
            .iter()
            .map(|notice| (notice.lease.as_ref().unwrap().lease_id, notice.resize))
            .collect();
        assert_eq!(told, [(id, Some(second)), (id, Some(first))]);
    }

    #[test]
    fn test_resize_lease_of_an_unknown_lease_changes_nothing() {
        let mut conn = memory_conn();
        let resize = lowered(320_000, 8.0, 4.0);
        let notice = resize_lease(&mut conn, LeaseId(404), &resize).unwrap();
        assert_eq!(notice, None);
        assert!(recent_session_notices(&mut conn, 10).unwrap().is_empty());
    }

    #[test]
    fn test_resize_of_an_unknown_cause_is_rejected() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        resize_lease(&mut conn, id, &lowered(320_000, 8.0, 4.0)).unwrap();
        sql_query("UPDATE lease_resizes SET cause = 'rescheduled'")
            .execute(&mut conn)
            .unwrap();
        let error = get_lease(&mut conn, id).unwrap_err();
        assert!(format!("{error:#}").contains("unknown value"), "{error:#}");
    }

    #[test]
    fn test_answer_resize_stores_the_hold_and_the_resize_and_notifies_only_when_asked() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let lowered = lowered(320_000, 8.0, 3.5);
        resize_lease(&mut conn, id, &lowered).unwrap();
        let kept = LeaseResize {
            at_ms: 330_000,
            from_cores: 3.5,
            to_cores: 8.0,
            cause: ResizeCause::Kept,
            measured_cores: None,
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        };

        let notice = answer_resize(&mut conn, id, Some(&kept), ResizeHold::Held, 330_000, false);

        assert_eq!(notice.unwrap(), None);
        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.profile.cores, 8.0);
        assert_eq!(lease.resizes, [lowered, kept]);
        assert_eq!(lease.resize_hold, Some(ResizeHold::Held));
        let reasons: Vec<String> = lease_events(&mut conn, id)
            .unwrap()
            .into_iter()
            .rev()
            .take(2)
            .map(|event| event.reason)
            .collect();
        assert_eq!(
            reasons,
            [
                "resize hold set to held",
                "resized from 3.5 to 8.0 cores (kept)"
            ]
        );
        let pending = undelivered_session_notices(&mut conn, &SessionKey("s1".into())).unwrap();
        assert_eq!(pending.len(), 1, "only allotd's own lower: {pending:?}");

        let more = LeaseResize {
            at_ms: 340_000,
            from_cores: 8.0,
            to_cores: 10.0,
            cause: ResizeCause::AskedMore,
            measured_cores: None,
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        };
        let told = answer_resize(&mut conn, id, Some(&more), ResizeHold::Held, 340_000, true)
            .unwrap()
            .unwrap();
        assert_eq!(told.resize, Some(more));
        assert_eq!(told.kind, NoticeKind::Resized);
    }

    #[test]
    fn test_answer_resize_without_a_resize_only_holds_and_an_unknown_lease_changes_nothing() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let notice = answer_resize(&mut conn, id, None, ResizeHold::Pinned, 3_000, true).unwrap();
        assert_eq!(notice, None);
        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(
            (lease.resize_hold, lease.resizes.len()),
            (Some(ResizeHold::Pinned), 0)
        );
        let missing = answer_resize(&mut conn, LeaseId(404), None, ResizeHold::Held, 3_000, true);
        assert_eq!(missing.unwrap(), None);
    }

    #[test]
    fn test_insert_lease_stores_a_pinned_hold_and_an_unknown_hold_is_rejected() {
        let mut conn = memory_conn();
        let draft = LeaseDraft {
            resize_hold: Some(ResizeHold::Pinned),
            ..sample_draft("s1", 1_000)
        };
        let lease = insert_lease(&mut conn, &draft).unwrap();
        assert_eq!(lease.resize_hold, Some(ResizeHold::Pinned));
        assert_eq!(get_lease(&mut conn, lease.id).unwrap(), Some(lease.clone()));
        sql_query("UPDATE leases SET resize_hold = 'frozen'")
            .execute(&mut conn)
            .unwrap();
        let error = get_lease(&mut conn, lease.id).unwrap_err();
        assert!(format!("{error:#}").contains("unknown value"), "{error:#}");
    }

    #[test]
    fn test_prune_drops_a_pruned_lease_with_its_resizes_and_their_notices() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        resize_lease(&mut conn, id, &lowered(320_000, 8.0, 4.0)).unwrap();
        transition_lease(&mut conn, id, LeaseState::Released, 400_000, "released").unwrap();

        let pruned = prune(&mut conn, &retention(20, 5_000), 45 * 86_400_000).unwrap();

        assert_eq!(pruned.leases, 1);
        assert!(recent_session_notices(&mut conn, 10).unwrap().is_empty());
        let resizes: i64 = lease_resizes::table.count().get_result(&mut conn).unwrap();
        assert_eq!(resizes, 0);
    }

    fn binding(root: Option<BoundProcess>) -> LeaseBinding {
        LeaseBinding {
            tool_use_id: "toolu_01AbC".into(),
            bound_at_ms: 2_500,
            root,
            guard: false,
            ended: false,
        }
    }

    const ROOT: BoundProcess = BoundProcess {
        pid: 30_112,
        start_time: 1_793_000_013,
    };

    fn next_report() -> LeaseBinding {
        LeaseBinding {
            tool_use_id: "toolu_02XyZ".into(),
            bound_at_ms: 4_000,
            root: None,
            guard: false,
            ended: false,
        }
    }

    /// The `allot guard` PID 30,200 reported after both tool calls.
    fn guard() -> LeaseBinding {
        LeaseBinding::guard(
            BoundProcess {
                pid: 30_200,
                start_time: 1_793_000_014,
            },
            4_500,
        )
    }

    #[test]
    fn test_set_bindings_stores_every_binding_and_replaces_the_earlier_set() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        assert!(
            get_lease(&mut conn, id)
                .unwrap()
                .unwrap()
                .bindings
                .is_empty()
        );

        assert!(set_bindings(&mut conn, id, &[binding(None)]).unwrap());
        assert_eq!(
            get_lease(&mut conn, id).unwrap().unwrap().bindings,
            [binding(None)]
        );
        let both = [binding(Some(ROOT)), next_report()];
        assert!(set_bindings(&mut conn, id, &both).unwrap());
        assert_eq!(get_lease(&mut conn, id).unwrap().unwrap().bindings, both);
        let listed = list_leases(&mut conn, &LeaseQuery::default()).unwrap();
        assert_eq!(listed[0].bindings, both);

        let guarded = [next_report(), guard()];
        assert!(set_bindings(&mut conn, id, &guarded).unwrap());
        assert_eq!(get_lease(&mut conn, id).unwrap().unwrap().bindings, guarded);
        assert!(set_bindings(&mut conn, id, &[next_report()]).unwrap());
        assert_eq!(
            get_lease(&mut conn, id).unwrap().unwrap().bindings,
            [next_report()]
        );
        assert!(!set_bindings(&mut conn, LeaseId(404), &[binding(None)]).unwrap());
        assert_eq!(lease_events(&mut conn, id).unwrap().len(), 2);
    }

    #[test]
    fn test_notice_of_a_bound_lease_names_its_newest_tool_call() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        let bindings = [binding(Some(ROOT)), next_report(), guard()];
        set_bindings(&mut conn, id, &bindings).unwrap();
        let ended = end_lease(&mut conn, id, EndCause::Killed, 5_000, "killed").unwrap();
        assert_eq!(ended.unwrap().bindings.len(), 3);
        let pending = undelivered_notices(&mut conn, &SessionKey("s1".into())).unwrap();
        assert_eq!(pending[0].tool_use_id.as_deref(), Some("toolu_02XyZ"));
        let recent = recent_notices(&mut conn, 5).unwrap();
        assert_eq!(recent[0].tool_use_id.as_deref(), Some("toolu_02XyZ"));
    }

    #[test]
    fn test_restored_lease_keeps_its_bindings() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        set_bindings(&mut conn, id, &[binding(Some(ROOT))]).unwrap();
        assert!(restore_lease(&mut conn, id, 99_000, 50_000).unwrap());
        let lease = get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.bindings, [binding(Some(ROOT))]);
        assert_eq!(lease.expires_at_ms, 99_000);
    }

    #[test]
    fn test_binding_with_a_partly_set_root_is_rejected() {
        let mut conn = memory_conn();
        let id = active_lease(&mut conn, "s1");
        set_bindings(&mut conn, id, &[binding(None)]).unwrap();
        sql_query("UPDATE lease_bindings SET root_pid = 30112")
            .execute(&mut conn)
            .unwrap();
        let error = get_lease(&mut conn, id).unwrap_err();
        assert!(format!("{error:#}").contains("partly set"), "{error:#}");
    }

    #[test]
    fn test_lease_end_cause_check_constraint_rejects_unknown_name() {
        let mut conn = memory_conn();
        active_lease(&mut conn, "s1");
        let result = sql_query("UPDATE leases SET end_cause = 'paused'").execute(&mut conn);
        assert!(result.is_err());
    }

    #[test]
    fn test_recent_runs_carry_session_and_cause_newest_first() {
        let mut conn = memory_conn();
        let lease_id = active_lease(&mut conn, "s1");
        let killed = JobRun {
            lease_id: Some(lease_id),
            session: Some(SessionKey("s1".into())),
            end_cause: Some(EndCause::Killed),
            ..sample_run("f", 3_000, None)
        };
        insert_job_run(&mut conn, &sample_run("f", 1_000, None)).unwrap();
        insert_job_run(&mut conn, &killed).unwrap();
        assert_eq!(
            recent_job_runs(&mut conn, "f", 1).unwrap(),
            std::slice::from_ref(&killed)
        );

        let recent = recent_runs(&mut conn, 10, 10, |_| None).unwrap();
        let older = sample_run("f", 1_000, None);
        assert_eq!(recent, [RecentRun::from(killed), RecentRun::from(older)]);
        assert_eq!(recent[0].end_cause, Some(EndCause::Killed));
        assert_eq!(recent[1].session, None);
    }

    #[test]
    fn test_recent_runs_carry_the_stats_of_their_own_job() {
        let mut conn = memory_conn();
        for (fingerprint, started_at_ms) in [("a", 1_000), ("b", 2_000), ("a", 3_000)] {
            insert_job_run(&mut conn, &sample_run(fingerprint, started_at_ms, None)).unwrap();
        }
        // Stand-in statistics that record how many runs of which job they were given.
        let stats = |runs: &[JobRun]| {
            let cores = if runs[0].fingerprint == "a" { 1.0 } else { 2.0 };
            let profile = JobProfile {
                cores,
                ..sample_draft("s1", 0).profile
            };
            Some(RunStats {
                runs: u32::try_from(runs.len()).unwrap(),
                median: profile,
                p90: profile,
                max: profile,
            })
        };

        let recent = recent_runs(&mut conn, 10, 10, stats).unwrap();

        let shown: Vec<(i64, u32, f32)> = recent
            .iter()
            .map(|run| {
                let stats = run.stats.unwrap();
                (run.started_at_ms, stats.runs, stats.median.cores)
            })
            .collect();
        assert_eq!(shown, [(3_000, 2, 1.0), (2_000, 1, 2.0), (1_000, 2, 1.0)]);
        let limited = recent_runs(&mut conn, 1, 1, stats).unwrap();
        assert_eq!(limited[0].stats.unwrap().runs, 1);
    }

    #[test]
    fn test_first_session_is_recorded_once() {
        let mut conn = memory_conn();
        assert_eq!(first_session_at_ms(&mut conn).unwrap(), None);
        assert_eq!(note_first_session(&mut conn, 5_000).unwrap(), 5_000);
        assert_eq!(note_first_session(&mut conn, 9_000).unwrap(), 5_000);
        assert_eq!(first_session_at_ms(&mut conn).unwrap(), Some(5_000));
    }

    #[test]
    fn test_meta_check_constraint_allows_only_one_row() {
        let mut conn = memory_conn();
        let result = sql_query("INSERT INTO meta (id, first_session_at_ms) VALUES (2, 1)")
            .execute(&mut conn);
        assert!(result.is_err());
    }
}
