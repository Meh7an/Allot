//! Diesel row structs and their conversions to the shared types.
//!
//! SQLite has no unsigned integers, so every `u64`/`u32` is stored as `i64` and checked on
//! the way back out. Enums are stored as their `as_str` names.

use allot_shared::{
    types::{
        AutomaticCall, BoundProcess, BusyUsage, EndCause, Holder, JobClass, JobProfile, JobRun,
        Lease, LeaseBinding, LeaseId, LeaseKind, LeaseResize, LeaseState, NoiseReport, NoticeId,
        ResizeCause, ResizeHold, ResourceUsage, SessionKey,
    },
    ui::{JobProcess, NoticeKind, NoticeLease, SessionNotice, UnleasedLoad},
};
use anyhow::{Context, anyhow, bail};
use diesel::prelude::*;

use super::{
    repo::{LeaseDraft, LeaseEvent},
    schema::{job_runs, lease_bindings, lease_events, lease_resizes, leases, notices},
};

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = leases, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct LeaseRow {
    id: i64,
    session_id: String,
    holder_pid: i64,
    holder_pid_start_time: i64,
    kind: String,
    state: String,
    class: Option<String>,
    cores: f32,
    ram_mb: i64,
    gpu_pct: f32,
    vram_mb: i64,
    est_secs: i64,
    label: String,
    requested_at_ms: i64,
    granted_at_ms: Option<i64>,
    ended_at_ms: Option<i64>,
    expires_at_ms: i64,
    cwd: String,
    end_cause: Option<String>,
    asked_cores: Option<f32>,
    min_cores: Option<f32>,
    declared_cores: Option<f32>,
    resize_hold: Option<String>,
    min_ram_mb: Option<i64>,
    asked_ram_mb: Option<i64>,
    auto_tool_use_id: Option<String>,
    auto_task_id: Option<String>,
    auto_agent_id: Option<String>,
}

impl TryFrom<LeaseRow> for Lease {
    type Error = anyhow::Error;

    fn try_from(row: LeaseRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: LeaseId(row.id),
            holder: Holder {
                session: SessionKey(row.session_id),
                pid: from_column(row.holder_pid, "leases.holder_pid")?,
                pid_start_time: from_column(
                    row.holder_pid_start_time,
                    "leases.holder_pid_start_time",
                )?,
            },
            kind: parse_name(&LeaseKind::ALL, LeaseKind::as_str, &row.kind, "leases.kind")?,
            state: parse_name(
                &LeaseState::ALL,
                LeaseState::as_str,
                &row.state,
                "leases.state",
            )?,
            class: row
                .class
                .as_deref()
                .map(|name| parse_name(&JobClass::ALL, JobClass::as_str, name, "leases.class"))
                .transpose()?,
            profile: JobProfile {
                cores: row.cores,
                ram_mb: from_column(row.ram_mb, "leases.ram_mb")?,
                gpu_pct: row.gpu_pct,
                vram_mb: from_column(row.vram_mb, "leases.vram_mb")?,
                est_secs: from_column(row.est_secs, "leases.est_secs")?,
            },
            asked_cores: row.asked_cores,
            asked_ram_mb: optional_column(row.asked_ram_mb, "leases.asked_ram_mb")?,
            min_cores: row.min_cores,
            min_ram_mb: optional_column(row.min_ram_mb, "leases.min_ram_mb")?,
            declared_cores: row.declared_cores,
            label: row.label,
            cwd: row.cwd,
            requested_at_ms: row.requested_at_ms,
            granted_at_ms: row.granted_at_ms,
            ended_at_ms: row.ended_at_ms,
            expires_at_ms: row.expires_at_ms,
            end_cause: row
                .end_cause
                .as_deref()
                .map(|name| end_cause(name, "leases.end_cause"))
                .transpose()?,
            // Stored in `lease_bindings`; the repository adds them.
            bindings: Vec::new(),
            // Stored in `lease_resizes`; the repository adds them.
            resizes: Vec::new(),
            resize_hold: row
                .resize_hold
                .as_deref()
                .map(|name| {
                    parse_name(
                        &ResizeHold::ALL,
                        ResizeHold::as_str,
                        name,
                        "leases.resize_hold",
                    )
                })
                .transpose()?,
            isolation: None,
            automatic: automatic_call(row.auto_tool_use_id, row.auto_task_id, row.auto_agent_id)?,
        })
    }
}

/// A new lease row; it always starts `Queued`.
#[derive(Debug, Insertable)]
#[diesel(table_name = leases)]
pub(super) struct NewLeaseRow<'a> {
    session_id: &'a str,
    holder_pid: i64,
    holder_pid_start_time: i64,
    kind: &'static str,
    state: &'static str,
    class: Option<&'static str>,
    cores: f32,
    ram_mb: i64,
    gpu_pct: f32,
    vram_mb: i64,
    est_secs: i64,
    label: &'a str,
    cwd: &'a str,
    requested_at_ms: i64,
    expires_at_ms: i64,
    asked_cores: f32,
    min_cores: f32,
    declared_cores: Option<f32>,
    resize_hold: Option<&'static str>,
    min_ram_mb: Option<i64>,
    asked_ram_mb: i64,
    auto_tool_use_id: Option<&'a str>,
    auto_agent_id: Option<&'a str>,
}

impl<'a> NewLeaseRow<'a> {
    pub(super) fn from_draft(draft: &'a LeaseDraft) -> anyhow::Result<Self> {
        let ram_mb = to_column(draft.profile.ram_mb, "profile.ram_mb")?;
        Ok(Self {
            session_id: &draft.holder.session.0,
            holder_pid: i64::from(draft.holder.pid),
            holder_pid_start_time: to_column(draft.holder.pid_start_time, "holder.pid_start_time")?,
            kind: draft.kind.as_str(),
            state: LeaseState::Queued.as_str(),
            class: draft.class.map(JobClass::as_str),
            cores: draft.profile.cores,
            ram_mb,
            gpu_pct: draft.profile.gpu_pct,
            vram_mb: to_column(draft.profile.vram_mb, "profile.vram_mb")?,
            est_secs: to_column(draft.profile.est_secs, "profile.est_secs")?,
            label: &draft.label,
            cwd: &draft.cwd,
            requested_at_ms: draft.requested_at_ms,
            expires_at_ms: draft.expires_at_ms,
            asked_cores: draft.profile.cores,
            min_cores: draft.min_cores,
            declared_cores: draft.declared_cores,
            resize_hold: draft.resize_hold.map(ResizeHold::as_str),
            min_ram_mb: optional_to_column(draft.min_ram_mb, "min_ram_mb")?,
            asked_ram_mb: ram_mb,
            // A new lease has no background task yet.
            auto_tool_use_id: draft
                .automatic
                .as_ref()
                .map(|call| call.tool_use_id.as_str()),
            auto_agent_id: draft
                .automatic
                .as_ref()
                .and_then(|call| call.agent_id.as_deref()),
        })
    }
}

/// One command reported under a lease.
#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = lease_bindings, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct BindingRow {
    pub(super) lease_id: i64,
    tool_use_id: String,
    bound_at_ms: i64,
    root_pid: Option<i64>,
    root_start_time: Option<i64>,
    guard: bool,
}

impl TryFrom<BindingRow> for LeaseBinding {
    type Error = anyhow::Error;

    fn try_from(row: BindingRow) -> anyhow::Result<Self> {
        let root = match (row.root_pid, row.root_start_time) {
            (Some(pid), Some(start_time)) => Some(BoundProcess {
                pid: from_column(pid, "lease_bindings.root_pid")?,
                start_time: from_column(start_time, "lease_bindings.root_start_time")?,
            }),
            (None, None) => None,
            _ => bail!("lease_bindings root columns are only partly set"),
        };
        Ok(Self {
            tool_use_id: row.tool_use_id,
            bound_at_ms: row.bound_at_ms,
            root,
            guard: row.guard,
            ended: false,
        })
    }
}

#[derive(Debug, Insertable)]
#[diesel(table_name = lease_bindings)]
pub(super) struct NewBindingRow<'a> {
    lease_id: i64,
    tool_use_id: &'a str,
    bound_at_ms: i64,
    root_pid: Option<i64>,
    root_start_time: Option<i64>,
    guard: bool,
}

impl<'a> NewBindingRow<'a> {
    pub(super) fn new(id: LeaseId, binding: &'a LeaseBinding) -> anyhow::Result<Self> {
        Ok(Self {
            lease_id: id.0,
            tool_use_id: &binding.tool_use_id,
            bound_at_ms: binding.bound_at_ms,
            root_pid: binding.root.map(|root| i64::from(root.pid)),
            root_start_time: binding
                .root
                .map(|root| to_column(root.start_time, "binding.root.start_time"))
                .transpose()?,
            guard: binding.guard,
        })
    }
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = lease_events, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct LeaseEventRow {
    lease_id: i64,
    at_ms: i64,
    from_state: Option<String>,
    to_state: String,
    reason: String,
}

impl TryFrom<LeaseEventRow> for LeaseEvent {
    type Error = anyhow::Error;

    fn try_from(row: LeaseEventRow) -> anyhow::Result<Self> {
        let state =
            |name: &str, column| parse_name(&LeaseState::ALL, LeaseState::as_str, name, column);
        Ok(Self {
            lease_id: LeaseId(row.lease_id),
            at_ms: row.at_ms,
            from_state: row
                .from_state
                .as_deref()
                .map(|name| state(name, "lease_events.from_state"))
                .transpose()?,
            to_state: state(&row.to_state, "lease_events.to_state")?,
            reason: row.reason,
        })
    }
}

#[derive(Debug, Insertable)]
#[diesel(table_name = lease_events)]
pub(super) struct NewLeaseEventRow<'a> {
    lease_id: i64,
    at_ms: i64,
    from_state: Option<&'static str>,
    to_state: &'static str,
    reason: &'a str,
}

impl<'a> NewLeaseEventRow<'a> {
    pub(super) fn new(
        lease_id: LeaseId,
        at_ms: i64,
        from_state: Option<LeaseState>,
        to_state: LeaseState,
        reason: &'a str,
    ) -> Self {
        Self {
            lease_id: lease_id.0,
            at_ms,
            from_state: from_state.map(LeaseState::as_str),
            to_state: to_state.as_str(),
            reason,
        }
    }
}

/// One resize of a running lease.
#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = lease_resizes, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct ResizeRow {
    pub(super) id: i64,
    pub(super) lease_id: i64,
    at_ms: i64,
    from_cores: f32,
    to_cores: f32,
    cause: String,
    measured_cores: Option<f32>,
    from_ram_mb: Option<i64>,
    to_ram_mb: Option<i64>,
    measured_ram_mb: Option<i64>,
}

impl TryFrom<ResizeRow> for LeaseResize {
    type Error = anyhow::Error;

    fn try_from(row: ResizeRow) -> anyhow::Result<Self> {
        Ok(Self {
            at_ms: row.at_ms,
            from_cores: row.from_cores,
            to_cores: row.to_cores,
            cause: parse_name(
                &ResizeCause::ALL,
                ResizeCause::as_str,
                &row.cause,
                "lease_resizes.cause",
            )?,
            measured_cores: row.measured_cores,
            from_ram_mb: optional_column(row.from_ram_mb, "lease_resizes.from_ram_mb")?,
            to_ram_mb: optional_column(row.to_ram_mb, "lease_resizes.to_ram_mb")?,
            measured_ram_mb: optional_column(row.measured_ram_mb, "lease_resizes.measured_ram_mb")?,
        })
    }
}

#[derive(Debug, Insertable)]
#[diesel(table_name = lease_resizes)]
pub(super) struct NewResizeRow {
    lease_id: i64,
    at_ms: i64,
    from_cores: f32,
    to_cores: f32,
    cause: &'static str,
    measured_cores: Option<f32>,
    from_ram_mb: Option<i64>,
    to_ram_mb: Option<i64>,
    measured_ram_mb: Option<i64>,
}

impl NewResizeRow {
    pub(super) fn new(lease_id: LeaseId, resize: &LeaseResize) -> anyhow::Result<Self> {
        Ok(Self {
            lease_id: lease_id.0,
            at_ms: resize.at_ms,
            from_cores: resize.from_cores,
            to_cores: resize.to_cores,
            cause: resize.cause.as_str(),
            measured_cores: resize.measured_cores,
            from_ram_mb: optional_to_column(resize.from_ram_mb, "resize.from_ram_mb")?,
            to_ram_mb: optional_to_column(resize.to_ram_mb, "resize.to_ram_mb")?,
            measured_ram_mb: optional_to_column(resize.measured_ram_mb, "resize.measured_ram_mb")?,
        })
    }
}

/// One session notice. A kill, removal or resize names its lease; an unleased-load notice
/// carries the load columns, and a resized notice its resize.
#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = notices, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct NoticeRow {
    id: i64,
    session_id: String,
    kind: String,
    at_ms: i64,
    delivered_at_ms: Option<i64>,
    pub(super) lease_id: Option<i64>,
    since_ms: Option<i64>,
    cores: Option<f32>,
    process_pid: Option<i64>,
    process_name: Option<String>,
    process_exe: Option<String>,
    pub(super) resize_id: Option<i64>,
}

impl NoticeRow {
    /// The notice, with `lease` the lease a kill, removal or resize is about and `resize` the
    /// resize it tells, when they are still stored.
    pub(super) fn into_notice(
        self,
        lease: Option<NoticeLease>,
        resize: Option<LeaseResize>,
    ) -> anyhow::Result<SessionNotice> {
        let kind = NoticeKind::parse(&self.kind)
            .with_context(|| format!("notices.kind holds unknown value {:?}", self.kind))?;
        let load = match kind {
            NoticeKind::UnleasedLoad => {
                let (Some(since_ms), Some(cores)) = (self.since_ms, self.cores) else {
                    bail!("unleased-load notice {} has no load", self.id);
                };
                let busiest = match (self.process_pid, self.process_name) {
                    (Some(pid), Some(name)) => Some(JobProcess {
                        pid: from_column(pid, "notices.process_pid")?,
                        name,
                        exe: self.process_exe,
                        bound: false,
                    }),
                    _ => None,
                };
                Some(UnleasedLoad {
                    since_ms,
                    cores,
                    busiest,
                })
            }
            _ => None,
        };
        let about_lease = kind.end_cause().is_some() || kind == NoticeKind::Resized;
        if about_lease && lease.is_none() {
            bail!("{} notice {} has no lease", kind.as_str(), self.id);
        }
        if kind == NoticeKind::Resized && resize.is_none() {
            bail!("resized notice {} has no resize", self.id);
        }
        Ok(SessionNotice {
            id: NoticeId(self.id),
            session: SessionKey(self.session_id),
            kind,
            at_ms: self.at_ms,
            delivered_at_ms: self.delivered_at_ms,
            lease,
            load,
            resize: resize.filter(|_| kind == NoticeKind::Resized),
        })
    }
}

#[derive(Debug, Insertable)]
#[diesel(table_name = notices)]
pub(super) struct NewNoticeRow<'a> {
    session_id: &'a str,
    kind: &'static str,
    at_ms: i64,
    lease_id: Option<i64>,
    since_ms: Option<i64>,
    cores: Option<f32>,
    process_pid: Option<i64>,
    process_name: Option<&'a str>,
    process_exe: Option<&'a str>,
    resize_id: Option<i64>,
}

impl<'a> NewNoticeRow<'a> {
    /// The notice of `kind` about `lease`, such as its end, that its session must be told about.
    pub(super) fn lease_end(lease: &'a Lease, kind: NoticeKind, at_ms: i64) -> Self {
        Self {
            session_id: &lease.holder.session.0,
            kind: kind.as_str(),
            at_ms,
            lease_id: Some(lease.id.0),
            since_ms: None,
            cores: None,
            process_pid: None,
            process_name: None,
            process_exe: None,
            resize_id: None,
        }
    }

    /// The notice that allotd resized `lease`, telling the stored resize `resize_id`.
    pub(super) fn resized(lease: &'a Lease, resize_id: i64, at_ms: i64) -> Self {
        Self {
            resize_id: Some(resize_id),
            ..Self::lease_end(lease, NoticeKind::Resized, at_ms)
        }
    }

    /// The notice of heavy work `session` ran with no active lease.
    pub(super) fn unleased(session: &'a SessionKey, at_ms: i64, load: &'a UnleasedLoad) -> Self {
        let busiest = load.busiest.as_ref();
        Self {
            session_id: &session.0,
            kind: NoticeKind::UnleasedLoad.as_str(),
            at_ms,
            lease_id: None,
            since_ms: Some(load.since_ms),
            cores: Some(load.cores),
            process_pid: busiest.map(|process| i64::from(process.pid)),
            process_name: busiest.map(|process| process.name.as_str()),
            process_exe: busiest.and_then(|process| process.exe.as_deref()),
            resize_id: None,
        }
    }
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = job_runs, check_for_backend(diesel::sqlite::Sqlite))]
pub(super) struct JobRunRow {
    lease_id: Option<i64>,
    fingerprint: String,
    command: String,
    cwd: String,
    declared_cores: f32,
    declared_ram_mb: i64,
    declared_gpu_pct: f32,
    declared_vram_mb: i64,
    declared_est_secs: i64,
    peak_cores: f32,
    avg_cores: f32,
    peak_ram_mb: i64,
    avg_ram_mb: i64,
    peak_gpu_pct: f32,
    avg_gpu_pct: f32,
    peak_vram_mb: i64,
    avg_vram_mb: i64,
    started_at_ms: i64,
    ended_at_ms: i64,
    noise_avg_cpu_pct: Option<f32>,
    noise_peak_cpu_pct: Option<f32>,
    noise_avg_gpu_pct: Option<f32>,
    noise_peak_gpu_pct: Option<f32>,
    noise_quiet_at_start: Option<bool>,
    overlapped: bool,
    busy_cores: Option<f32>,
    busy_gpu_pct: Option<f32>,
    session: Option<String>,
    end_cause: Option<String>,
    lease_peak_ram_mb: Option<i64>,
    ram_shrunk: bool,
}

impl TryFrom<JobRunRow> for JobRun {
    type Error = anyhow::Error;

    fn try_from(row: JobRunRow) -> anyhow::Result<Self> {
        let noise = match (
            row.noise_avg_cpu_pct,
            row.noise_peak_cpu_pct,
            row.noise_avg_gpu_pct,
            row.noise_peak_gpu_pct,
            row.noise_quiet_at_start,
        ) {
            (
                Some(avg_cpu_pct),
                Some(peak_cpu_pct),
                Some(avg_gpu_pct),
                Some(peak_gpu_pct),
                Some(quiet_at_start),
            ) => Some(NoiseReport {
                avg_cpu_pct,
                peak_cpu_pct,
                avg_gpu_pct,
                peak_gpu_pct,
                quiet_at_start,
            }),
            (None, None, None, None, None) => None,
            _ => bail!("job_runs noise columns are only partly set"),
        };
        let busy = match (row.busy_cores, row.busy_gpu_pct) {
            (Some(cores), Some(gpu_pct)) => Some(BusyUsage { cores, gpu_pct }),
            (None, None) => None,
            _ => bail!("job_runs busy columns are only partly set"),
        };
        Ok(Self {
            lease_id: row.lease_id.map(LeaseId),
            session: row.session.map(SessionKey),
            end_cause: row
                .end_cause
                .as_deref()
                .map(|name| end_cause(name, "job_runs.end_cause"))
                .transpose()?,
            fingerprint: row.fingerprint,
            command: row.command,
            cwd: row.cwd,
            declared: JobProfile {
                cores: row.declared_cores,
                ram_mb: from_column(row.declared_ram_mb, "job_runs.declared_ram_mb")?,
                gpu_pct: row.declared_gpu_pct,
                vram_mb: from_column(row.declared_vram_mb, "job_runs.declared_vram_mb")?,
                est_secs: from_column(row.declared_est_secs, "job_runs.declared_est_secs")?,
            },
            peak: ResourceUsage {
                cores: row.peak_cores,
                ram_mb: from_column(row.peak_ram_mb, "job_runs.peak_ram_mb")?,
                gpu_pct: row.peak_gpu_pct,
                vram_mb: from_column(row.peak_vram_mb, "job_runs.peak_vram_mb")?,
            },
            lease_peak_ram_mb: row
                .lease_peak_ram_mb
                .map(|mb| from_column(mb, "job_runs.lease_peak_ram_mb"))
                .transpose()?,
            avg: ResourceUsage {
                cores: row.avg_cores,
                ram_mb: from_column(row.avg_ram_mb, "job_runs.avg_ram_mb")?,
                gpu_pct: row.avg_gpu_pct,
                vram_mb: from_column(row.avg_vram_mb, "job_runs.avg_vram_mb")?,
            },
            busy,
            started_at_ms: row.started_at_ms,
            ended_at_ms: row.ended_at_ms,
            noise,
            overlapped: row.overlapped,
            ram_shrunk: row.ram_shrunk,
        })
    }
}

#[derive(Debug, Insertable)]
#[diesel(table_name = job_runs)]
pub(super) struct NewJobRunRow<'a> {
    lease_id: Option<i64>,
    fingerprint: &'a str,
    command: &'a str,
    cwd: &'a str,
    declared_cores: f32,
    declared_ram_mb: i64,
    declared_gpu_pct: f32,
    declared_vram_mb: i64,
    declared_est_secs: i64,
    peak_cores: f32,
    avg_cores: f32,
    peak_ram_mb: i64,
    avg_ram_mb: i64,
    peak_gpu_pct: f32,
    avg_gpu_pct: f32,
    peak_vram_mb: i64,
    avg_vram_mb: i64,
    started_at_ms: i64,
    ended_at_ms: i64,
    noise_avg_cpu_pct: Option<f32>,
    noise_peak_cpu_pct: Option<f32>,
    noise_avg_gpu_pct: Option<f32>,
    noise_peak_gpu_pct: Option<f32>,
    noise_quiet_at_start: Option<bool>,
    overlapped: bool,
    busy_cores: Option<f32>,
    busy_gpu_pct: Option<f32>,
    session: Option<&'a str>,
    end_cause: Option<&'static str>,
    lease_peak_ram_mb: Option<i64>,
    ram_shrunk: bool,
}

impl<'a> NewJobRunRow<'a> {
    pub(super) fn from_run(run: &'a JobRun) -> anyhow::Result<Self> {
        Ok(Self {
            lease_id: run.lease_id.map(|id| id.0),
            fingerprint: &run.fingerprint,
            command: &run.command,
            cwd: &run.cwd,
            declared_cores: run.declared.cores,
            declared_ram_mb: to_column(run.declared.ram_mb, "declared.ram_mb")?,
            declared_gpu_pct: run.declared.gpu_pct,
            declared_vram_mb: to_column(run.declared.vram_mb, "declared.vram_mb")?,
            declared_est_secs: to_column(run.declared.est_secs, "declared.est_secs")?,
            peak_cores: run.peak.cores,
            avg_cores: run.avg.cores,
            peak_ram_mb: to_column(run.peak.ram_mb, "peak.ram_mb")?,
            avg_ram_mb: to_column(run.avg.ram_mb, "avg.ram_mb")?,
            peak_gpu_pct: run.peak.gpu_pct,
            avg_gpu_pct: run.avg.gpu_pct,
            peak_vram_mb: to_column(run.peak.vram_mb, "peak.vram_mb")?,
            avg_vram_mb: to_column(run.avg.vram_mb, "avg.vram_mb")?,
            started_at_ms: run.started_at_ms,
            ended_at_ms: run.ended_at_ms,
            noise_avg_cpu_pct: run.noise.map(|noise| noise.avg_cpu_pct),
            noise_peak_cpu_pct: run.noise.map(|noise| noise.peak_cpu_pct),
            noise_avg_gpu_pct: run.noise.map(|noise| noise.avg_gpu_pct),
            noise_peak_gpu_pct: run.noise.map(|noise| noise.peak_gpu_pct),
            noise_quiet_at_start: run.noise.map(|noise| noise.quiet_at_start),
            overlapped: run.overlapped,
            busy_cores: run.busy.map(|busy| busy.cores),
            busy_gpu_pct: run.busy.map(|busy| busy.gpu_pct),
            session: run.session.as_ref().map(|session| session.0.as_str()),
            end_cause: run.end_cause.map(EndCause::as_str),
            lease_peak_ram_mb: run
                .lease_peak_ram_mb
                .map(|mb| to_column(mb, "lease_peak_ram_mb"))
                .transpose()?,
            ram_shrunk: run.ram_shrunk,
        })
    }
}

fn from_column<T: TryFrom<i64>>(value: i64, column: &str) -> anyhow::Result<T> {
    T::try_from(value).map_err(|_| anyhow!("{column} holds {value}, which is out of range"))
}

fn to_column(value: u64, field: &str) -> anyhow::Result<i64> {
    i64::try_from(value).with_context(|| format!("{field} is {value}, too large to store"))
}

fn optional_column<T: TryFrom<i64>>(value: Option<i64>, column: &str) -> anyhow::Result<Option<T>> {
    value.map(|value| from_column(value, column)).transpose()
}

/// The call of an automatic lease from its three columns; a task or an agent with no call is
/// corrupt.
fn automatic_call(
    tool_use_id: Option<String>,
    background_task_id: Option<String>,
    agent_id: Option<String>,
) -> anyhow::Result<Option<AutomaticCall>> {
    match (tool_use_id, &background_task_id, &agent_id) {
        (Some(tool_use_id), ..) => Ok(Some(AutomaticCall {
            tool_use_id,
            background_task_id,
            agent_id,
        })),
        (None, None, None) => Ok(None),
        (None, Some(_), _) => {
            bail!("leases.auto_task_id is set but leases.auto_tool_use_id is not")
        }
        (None, None, Some(_)) => {
            bail!("leases.auto_agent_id is set but leases.auto_tool_use_id is not")
        }
    }
}

fn optional_to_column(value: Option<u64>, field: &str) -> anyhow::Result<Option<i64>> {
    value.map(|value| to_column(value, field)).transpose()
}

fn end_cause(text: &str, column: &str) -> anyhow::Result<EndCause> {
    parse_name(&EndCause::ALL, EndCause::as_str, text, column)
}

fn parse_name<T: Copy>(
    all: &[T],
    name: fn(T) -> &'static str,
    text: &str,
    column: &str,
) -> anyhow::Result<T> {
    all.iter()
        .copied()
        .find(|&item| name(item) == text)
        .with_context(|| format!("{column} holds unknown value {text:?}"))
}
