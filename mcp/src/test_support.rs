use std::{
    future::Future,
    sync::{Mutex, MutexGuard, PoisonError},
};

use allot_client::{ClientError, Result};
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, AnswerRequest, AnswerResponse, CanFitRequest,
        HeartbeatResponse, LeaseQuery, NextReservation, ProfileSpec, ReleaseResponse, ResizeAnswer,
        RunReport, Verdict,
    },
    config::ResizePin,
    types::{
        Accuracy, CpuStats, EndCause, GpuAdapter, GpuEngines, GpuSource, Holder, JobClass,
        JobProfile, Lease, LeaseId, LeaseKind, LeaseResize, LeaseState, MemStats, NoiseReport,
        ProcessUsage, ResizeCause, ResizeHold, ResourceUsage, Rolling, SessionKey, SessionUsage,
        Snapshot,
    },
    ui::Notice,
};

use crate::daemon::DaemonApi;

pub(crate) fn holder(session: &str) -> Holder {
    Holder {
        session: SessionKey(session.into()),
        pid: 60_012,
        pid_start_time: 1,
    }
}

fn steady(value: f32) -> Rolling {
    Rolling {
        avg_1s: value,
        avg_10s: value,
        avg_60s: value,
    }
}

/// A 16-core machine with one GPU and two sessions, `me` and `them`.
pub(crate) fn snapshot() -> Snapshot {
    let session = |name: &str, cores: f32| SessionUsage {
        holder: holder(name),
        usage: ResourceUsage {
            cores,
            ..ResourceUsage::default()
        },
        cores_10s: cores,
        processes: vec![ProcessUsage {
            pid: 7,
            name: "cargo.exe".into(),
            exe: None,
            usage: ResourceUsage::default(),
        }],
        gaps: Vec::new(),
    };
    Snapshot {
        taken_at_ms: 0,
        cpu: CpuStats {
            logical_cores: 16,
            usage_pct: steady(25.0),
            per_core_pct: vec![25.0; 16],
        },
        memory: MemStats {
            total_mb: 32_768,
            used_mb: 8_000,
            available_mb: 24_768,
            commit_used_mb: 9_000,
            commit_limit_mb: 65_536,
            reclaimable_mb: 0,
            pressure: None,
        },
        gpus: vec![GpuAdapter {
            name: "Test GPU".into(),
            luid: "0x00000000_0x00000001".into(),
            engines: GpuEngines {
                three_d_pct: steady(40.0),
                ..GpuEngines::default()
            },
            dedicated_used_mb: 2_048,
            dedicated_total_mb: Some(12_288),
            shared_used_mb: 0,
            unified_memory: false,
            source: GpuSource::Pdh,
            process_load: Accuracy::Exact,
            process_memory: Accuracy::Exact,
        }],
        sessions: vec![session("me", 2.0), session("them", 3.0)],
        unattributed: ResourceUsage::default(),
        drives: Vec::new(),
    }
}

/// An in-memory daemon. Every request is granted at once, except `gpu_heavy` ones, which
/// stay queued.
#[derive(Debug, Default)]
pub(crate) struct MockDaemon {
    unreachable: bool,
    interrupted: bool,
    state: Mutex<MockState>,
}

#[derive(Debug, Default)]
struct MockState {
    leases: Vec<Lease>,
    next_id: i64,
    heartbeats: Vec<LeaseId>,
    releases: Vec<LeaseId>,
    delivered: Vec<LeaseId>,
    answers: Vec<(LeaseId, SessionKey, AnswerRequest)>,
}

impl MockDaemon {
    /// A daemon every call fails to reach.
    pub(crate) fn unreachable() -> Self {
        Self {
            unreachable: true,
            ..Self::default()
        }
    }

    /// A daemon that receives every call but never answers, as when it crashes mid-request.
    pub(crate) fn interrupted() -> Self {
        Self {
            interrupted: true,
            ..Self::default()
        }
    }

    pub(crate) fn add_lease(&self, lease: Lease) {
        self.lock().leases.push(lease);
    }

    pub(crate) fn heartbeats(&self) -> Vec<LeaseId> {
        self.lock().heartbeats.clone()
    }

    pub(crate) fn answers(&self) -> Vec<(LeaseId, SessionKey, AnswerRequest)> {
        self.lock().answers.clone()
    }

    pub(crate) fn releases(&self) -> Vec<LeaseId> {
        self.lock().releases.clone()
    }

    /// Ends lease `id` as the user's kill or removal does.
    pub(crate) fn stop(&self, id: LeaseId, cause: EndCause) {
        let mut state = self.lock();
        let lease = state.leases.iter_mut().find(|lease| lease.id == id);
        let lease = lease.expect("stop needs a known lease");
        lease.state = LeaseState::Expired;
        lease.end_cause = Some(cause);
        lease.ended_at_ms = Some(5_000);
    }

    /// Ends lease `id` as allotd does once it was granted and then sat unused.
    pub(crate) fn expire_unused(&self, id: LeaseId) {
        let mut state = self.lock();
        let lease = state.leases.iter_mut().find(|lease| lease.id == id);
        let lease = lease.expect("expire_unused needs a known lease");
        lease.state = LeaseState::Expired;
        lease.end_cause = Some(EndCause::Expired);
        lease.granted_at_ms = Some(1_000);
        lease.ended_at_ms = Some(5_000);
    }

    /// The notices marked delivered, in order.
    pub(crate) fn delivered(&self) -> Vec<LeaseId> {
        self.lock().delivered.clone()
    }

    pub(crate) fn leases_count(&self) -> usize {
        self.lock().leases.len()
    }

    /// The working directory of every lease, in the order they were acquired.
    pub(crate) fn lease_cwds(&self) -> Vec<String> {
        self.lock()
            .leases
            .iter()
            .map(|lease| lease.cwd.clone())
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, MockState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn reply<T: Send>(&self, make: impl FnOnce(&mut MockState) -> Result<T>) -> Result<T> {
        if self.unreachable {
            return Err(ClientError::Unreachable {
                url: "http://127.0.0.1:47823".into(),
                reason: "connection refused".into(),
            });
        }
        if self.interrupted {
            return Err(ClientError::Interrupted {
                url: "http://127.0.0.1:47823".into(),
                reason: "connection closed before message completed".into(),
            });
        }
        make(&mut self.lock())
    }
}

fn verdict(fits: bool) -> Verdict {
    Verdict {
        fits,
        reasons: vec![],
        wait_estimate_secs: None,
        benchmark: None,
    }
}

fn not_found(id: LeaseId) -> ClientError {
    ClientError::Http {
        status: 404,
        message: format!("lease {} is not tracked", id.0),
    }
}

/// A lease for `holder`, numbered `id`.
pub(crate) fn lease(id: i64, holder: Holder, state: LeaseState) -> Lease {
    Lease {
        id: LeaseId(id),
        holder,
        kind: LeaseKind::Normal,
        state,
        class: Some(JobClass::CpuHeavy),
        profile: JobProfile {
            cores: 8.0,
            ram_mb: 4_096,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 300,
        },
        label: "cargo build".into(),
        cwd: String::new(),
        requested_at_ms: 0,
        granted_at_ms: None,
        ended_at_ms: None,
        expires_at_ms: 60_000,
        end_cause: None,
        bindings: Vec::new(),
        asked_cores: None,
        asked_ram_mb: None,
        min_cores: None,
        min_ram_mb: None,
        declared_cores: None,
        resizes: Vec::new(),
        resize_hold: None,
        isolation: None,
        automatic: None,
    }
}

impl DaemonApi for MockDaemon {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot>> + Send {
        let result = self.reply(|_| Ok(snapshot()));
        async move { result }
    }

    fn can_fit(&self, request: &CanFitRequest) -> impl Future<Output = Result<Verdict>> + Send {
        let fits = request.profile != ProfileSpec::Class(JobClass::GpuHeavy);
        // Echoes the history inputs so tests can see what the tool sent.
        let history = request.label.as_ref().map(|label| {
            format!(
                "history of {label} in {}",
                request.cwd.as_deref().unwrap_or("?")
            )
        });
        let result = self.reply(|_| {
            Ok(Verdict {
                fits,
                reasons: if fits {
                    history.into_iter().collect()
                } else {
                    vec!["GPU: busy".into()]
                },
                wait_estimate_secs: (!fits).then_some(30),
                benchmark: None,
            })
        });
        async move { result }
    }

    fn acquire(
        &self,
        request: &AcquireRequest,
    ) -> impl Future<Output = Result<AcquireResponse>> + Send {
        let request = request.clone();
        let result = self.reply(|state| {
            state.next_id += 1;
            let queued = request.profile == ProfileSpec::Class(JobClass::GpuHeavy);
            let mut lease = lease(
                state.next_id,
                request.holder,
                if queued {
                    LeaseState::Queued
                } else {
                    LeaseState::Active
                },
            );
            lease.kind = request.kind;
            lease.label = request.label;
            lease.cwd = request.cwd.unwrap_or_default();
            state.leases.push(lease.clone());
            Ok(AcquireResponse {
                lease,
                verdict: verdict(!queued),
            })
        });
        async move { result }
    }

    /// Grants the queued lease at once.
    fn wait(
        &self,
        id: LeaseId,
        _session: &SessionKey,
        _wait_timeout_secs: u64,
    ) -> impl Future<Output = Result<AcquireResponse>> + Send {
        let result = self.reply(|state| {
            let lease = state.leases.iter_mut().find(|lease| lease.id == id);
            let lease = lease.ok_or_else(|| not_found(id))?;
            if lease.state == LeaseState::Queued {
                lease.state = LeaseState::Active;
            }
            Ok(AcquireResponse {
                lease: lease.clone(),
                verdict: verdict(true),
            })
        });
        async move { result }
    }

    fn heartbeat(
        &self,
        id: LeaseId,
        _session: &SessionKey,
    ) -> impl Future<Output = Result<HeartbeatResponse>> + Send {
        let result = self.reply(|state| {
            state.heartbeats.push(id);
            let lease = state.leases.iter().find(|lease| lease.id == id);
            let lease = lease.ok_or_else(|| not_found(id))?;
            Ok(HeartbeatResponse {
                state: lease.state,
                expires_at_ms: lease.expires_at_ms,
                end_cause: lease.end_cause,
            })
        });
        async move { result }
    }

    /// An active lease comes back with what its run used and a lowered next reservation, a
    /// benchmark lease also with a small noise report.
    fn release(
        &self,
        id: LeaseId,
        _session: &SessionKey,
    ) -> impl Future<Output = Result<ReleaseResponse>> + Send {
        let result = self.reply(|state| {
            state.releases.push(id);
            let lease = state.leases.iter_mut().find(|lease| lease.id == id);
            let lease = lease.ok_or_else(|| not_found(id))?;
            let ran = lease.state == LeaseState::Active;
            if !matches!(lease.state, LeaseState::Released | LeaseState::Expired) {
                lease.state = LeaseState::Released;
                lease.end_cause = Some(EndCause::Released);
            }
            let used = JobProfile {
                cores: 2.0,
                ram_mb: 1_000,
                ..lease.profile
            };
            let noise = (lease.kind == LeaseKind::BenchmarkExclusive).then_some(NoiseReport {
                avg_cpu_pct: 1.5,
                peak_cpu_pct: 4.0,
                avg_gpu_pct: 0.0,
                peak_gpu_pct: 0.0,
                quiet_at_start: true,
            });
            Ok(ReleaseResponse {
                already_ended: !ran && lease.automatic.is_some(),
                lease: lease.clone(),
                noise,
                run: ran.then_some(RunReport {
                    used,
                    counted: true,
                }),
                next: ran.then(|| NextReservation {
                    profile: JobProfile {
                        cores: 2.2,
                        ram_mb: 1_100,
                        ..used
                    },
                    reasons: vec![
                        "cores 2.2 from p90 of 3 past run(s) plus 10% (declared 8.0)".into(),
                    ],
                }),
            })
        });
        async move { result }
    }

    /// `more` grows to the cores and RAM asked for at once and `pin` pins the lease's label;
    /// both, like `keep`, hold the lease. Another session's lease is refused as allotd refuses
    /// it.
    fn answer(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &AnswerRequest,
    ) -> impl Future<Output = Result<AnswerResponse>> + Send {
        let result = self.reply(|state| {
            state.answers.push((id, session.clone(), *request));
            let lease = state.leases.iter_mut().find(|lease| lease.id == id);
            let lease = lease.ok_or_else(|| not_found(id))?;
            if &lease.holder.session != session {
                return Err(ClientError::Http {
                    status: 403,
                    message: format!("lease {} belongs to another session", id.0),
                });
            }
            let held = lease.profile;
            let wanted = request.cores.unwrap_or(held.cores);
            let wanted_mb = request.ram_mb.unwrap_or(held.ram_mb);
            let (cause, hold, pin) = match request.answer {
                ResizeAnswer::Pin => {
                    let pin = ResizePin {
                        ram_mb: Some(wanted_mb),
                        job: format!("{}|{}", lease.label, lease.cwd),
                        cores: wanted,
                    };
                    (ResizeCause::Pinned, ResizeHold::Pinned, Some(pin))
                }
                ResizeAnswer::Keep => (ResizeCause::Kept, ResizeHold::Held, None),
                _ => (ResizeCause::AskedMore, ResizeHold::Held, None),
            };
            let more_ram = wanted_mb > held.ram_mb;
            let resize = (wanted > held.cores || more_ram).then_some(LeaseResize {
                at_ms: 5_000,
                from_cores: held.cores,
                to_cores: wanted,
                cause,
                measured_cores: None,
                from_ram_mb: more_ram.then_some(held.ram_mb),
                to_ram_mb: more_ram.then_some(wanted_mb),
                measured_ram_mb: None,
            });
            if let Some(resize) = resize {
                lease.profile.cores = wanted;
                lease.profile.ram_mb = wanted_mb;
                lease.resizes.push(resize);
            }
            lease.resize_hold = Some(hold);
            Ok(AnswerResponse {
                lease: lease.clone(),
                resize,
                pin,
            })
        });
        async move { result }
    }

    fn leases(&self, query: &LeaseQuery) -> impl Future<Output = Result<Vec<Lease>>> + Send {
        let result = self.reply(|state| {
            let matching = state.leases.iter().filter(|lease| {
                query
                    .session
                    .as_ref()
                    .is_none_or(|s| &lease.holder.session == s)
                    && query.state.is_none_or(|s| lease.state == s)
            });
            Ok(matching.cloned().collect())
        });
        async move { result }
    }

    fn register_session(&self, _holder: &Holder) -> impl Future<Output = Result<()>> + Send {
        let result = self.reply(|_| Ok(()));
        async move { result }
    }

    fn notices(&self, session: &SessionKey) -> impl Future<Output = Result<Vec<Notice>>> + Send {
        let result = self.reply(|state| {
            let pending = state.leases.iter().filter(|lease| {
                &lease.holder.session == session
                    && is_notice(lease)
                    && !state.delivered.contains(&lease.id)
            });
            Ok(pending
                .map(|lease| Notice {
                    lease_id: lease.id,
                    session: lease.holder.session.clone(),
                    cause: lease.end_cause.unwrap_or(EndCause::Killed),
                    command: lease.label.clone(),
                    tool_use_id: None,
                    ended_at_ms: lease.ended_at_ms.unwrap_or_default(),
                    delivered_at_ms: None,
                })
                .collect())
        });
        async move { result }
    }

    fn mark_delivered(
        &self,
        id: LeaseId,
        _session: &SessionKey,
    ) -> impl Future<Output = Result<bool>> + Send {
        let result = self.reply(|state| {
            let lease = state.leases.iter().find(|lease| lease.id == id);
            let lease = lease.ok_or_else(|| not_found(id))?;
            if !is_notice(lease) || state.delivered.contains(&id) {
                return Ok(false);
            }
            state.delivered.push(id);
            Ok(true)
        });
        async move { result }
    }
}

fn is_notice(lease: &Lease) -> bool {
    matches!(lease.end_cause, Some(EndCause::Killed | EndCause::Removed))
}
