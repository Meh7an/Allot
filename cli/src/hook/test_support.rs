//! A fake daemon and sample leases and notices for the hook tests.

use std::cell::RefCell;

use allot_client::ClientError;
use allot_shared::{
    api::{
        AcquireRequest, AcquireResponse, BindRequest, CallEndedRequest, CallNotStartedRequest,
        StopRequest, Verdict,
    },
    types::{
        EndCause, Holder, JobProfile, Lease, LeaseId, LeaseKind, LeaseResize, LeaseState, NoticeId,
        ResizeCause, SessionKey,
    },
    ui::{JobProcess, NoticeKind, NoticeLease, SessionNotice, UnleasedLoad},
};

use super::HookDaemon;

pub const FIXTURE_SESSION: &str = "00000000-0000-4000-8000-000000000001";

/// How the fake allotd answers a request for an automatic lease.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Acquire {
    /// Grants the lease at once, tied to the call.
    #[default]
    Grants,
    /// Queues it: there is no room, and the wait ends with the request still queued.
    Queues,
    /// The user removes it from the queue while the hook waits.
    Removed,
    /// It ends unheard while the hook waits, without the user: allotd dropped it.
    Expires,
    /// An allotd from before automatic leases: grants an explicit lease without the mark.
    DropsTheMark,
    /// Refuses it with this status.
    Refuses(u16),
    /// Takes too long to answer.
    TimesOut,
}

/// Answers from fixed leases and notices and records what the hooks sent.
#[derive(Debug, Default)]
pub struct FakeDaemon {
    pub leases: Vec<Lease>,
    pub notices: Vec<SessionNotice>,
    /// Notices another channel marks delivered between the list and the mark.
    pub taken_elsewhere: Vec<NoticeId>,
    /// Every call fails as if allotd were not running.
    pub down: bool,
    pub fail_bind: bool,
    pub acquire: Acquire,
    /// The lease ID the fake allotd gives a requested lease.
    pub next_id: i64,
    pub(in crate::hook) acquires: RefCell<Vec<AcquireRequest>>,
    pub(in crate::hook) releases: RefCell<Vec<LeaseId>>,
    pub(in crate::hook) asked: RefCell<Vec<String>>,
    pub(in crate::hook) binds: RefCell<Vec<(LeaseId, BindRequest)>>,
    pub(in crate::hook) ends: RefCell<Vec<CallEndedRequest>>,
    pub(in crate::hook) not_starts: RefCell<Vec<CallNotStartedRequest>>,
    pub(in crate::hook) stops: RefCell<Vec<StopRequest>>,
    pub(in crate::hook) delivered: RefCell<Vec<NoticeId>>,
}

impl FakeDaemon {
    /// The sessions whose leases were asked for.
    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    pub fn binds(&self) -> Vec<(LeaseId, BindRequest)> {
        self.binds.borrow().clone()
    }

    /// The requests for a lease, in order.
    pub fn acquires(&self) -> Vec<AcquireRequest> {
        self.acquires.borrow().clone()
    }

    /// The leases released, in order.
    pub fn releases(&self) -> Vec<LeaseId> {
        self.releases.borrow().clone()
    }

    /// The calls reported as never started, in order.
    pub fn not_starts(&self) -> Vec<CallNotStartedRequest> {
        self.not_starts.borrow().clone()
    }

    /// The turn ends reported, in order.
    pub fn stops(&self) -> Vec<StopRequest> {
        self.stops.borrow().clone()
    }

    /// The notices marked delivered, in order.
    pub fn delivered(&self) -> Vec<NoticeId> {
        self.delivered.borrow().clone()
    }

    fn up(&self) -> allot_client::Result<()> {
        if self.down { Err(down()) } else { Ok(()) }
    }
}

impl HookDaemon for FakeDaemon {
    fn leases(&self, session: &SessionKey) -> allot_client::Result<Vec<Lease>> {
        self.up()?;
        self.asked.borrow_mut().push(session.0.clone());
        Ok(self.leases.clone())
    }

    fn acquire(&self, request: &AcquireRequest) -> allot_client::Result<AcquireResponse> {
        self.up()?;
        self.acquires.borrow_mut().push(request.clone());
        let state = match self.acquire {
            Acquire::Grants | Acquire::DropsTheMark => LeaseState::Active,
            Acquire::Queues => LeaseState::Queued,
            Acquire::Removed => LeaseState::Released,
            Acquire::Expires => LeaseState::Expired,
            Acquire::Refuses(status) => {
                return Err(ClientError::Http {
                    status,
                    message: "refused".into(),
                });
            }
            Acquire::TimesOut => {
                return Err(ClientError::Interrupted {
                    url: "http://127.0.0.1:47823".into(),
                    reason: "operation timed out".into(),
                });
            }
        };
        let granted = Lease {
            holder: request.holder.clone(),
            label: request.label.clone(),
            cwd: request.cwd.clone().unwrap_or_default(),
            granted_at_ms: (state == LeaseState::Active).then_some(1_000),
            end_cause: match self.acquire {
                Acquire::Removed => Some(EndCause::Removed),
                Acquire::Expires => Some(EndCause::Expired),
                _ => None,
            },
            automatic: request
                .automatic
                .clone()
                .filter(|_| self.acquire != Acquire::DropsTheMark),
            ..lease(self.next_id.max(1), state, cpu())
        };
        Ok(AcquireResponse {
            lease: granted,
            verdict: Verdict {
                fits: state == LeaseState::Active,
                reasons: match self.acquire {
                    Acquire::Queues => vec!["benchmark lease 7 holds the machine".to_owned()],
                    _ => Vec::new(),
                },
                wait_estimate_secs: (self.acquire == Acquire::Queues).then_some(205),
                benchmark: None,
            },
        })
    }

    fn release(&self, id: LeaseId, _session: &SessionKey) -> allot_client::Result<()> {
        self.up()?;
        self.releases.borrow_mut().push(id);
        Ok(())
    }

    fn bind(
        &self,
        id: LeaseId,
        _session: &SessionKey,
        request: &BindRequest,
    ) -> allot_client::Result<()> {
        self.up()?;
        if self.fail_bind {
            return Err(ClientError::Http {
                status: 409,
                message: "lease 1 is not active".into(),
            });
        }
        self.binds.borrow_mut().push((id, request.clone()));
        Ok(())
    }

    fn end_call(&self, request: &CallEndedRequest) -> allot_client::Result<()> {
        self.up()?;
        self.ends.borrow_mut().push(request.clone());
        Ok(())
    }

    fn not_started(&self, request: &CallNotStartedRequest) -> allot_client::Result<()> {
        self.up()?;
        self.not_starts.borrow_mut().push(request.clone());
        Ok(())
    }

    fn stopped(&self, request: &StopRequest) -> allot_client::Result<()> {
        self.up()?;
        self.stops.borrow_mut().push(request.clone());
        Ok(())
    }

    fn notices(&self, _session: &SessionKey) -> allot_client::Result<Vec<SessionNotice>> {
        self.up()?;
        let delivered = self.delivered.borrow();
        Ok(self
            .notices
            .iter()
            .filter(|notice| !delivered.contains(&notice.id))
            .cloned()
            .collect())
    }

    fn mark_delivered(&self, id: NoticeId, _session: &SessionKey) -> allot_client::Result<bool> {
        self.up()?;
        if self.taken_elsewhere.contains(&id) || self.delivered.borrow().contains(&id) {
            return Ok(false);
        }
        self.delivered.borrow_mut().push(id);
        Ok(true)
    }
}

impl HookDaemon for &FakeDaemon {
    fn leases(&self, session: &SessionKey) -> allot_client::Result<Vec<Lease>> {
        (*self).leases(session)
    }

    fn acquire(&self, request: &AcquireRequest) -> allot_client::Result<AcquireResponse> {
        (*self).acquire(request)
    }

    fn release(&self, id: LeaseId, session: &SessionKey) -> allot_client::Result<()> {
        (*self).release(id, session)
    }

    fn bind(
        &self,
        id: LeaseId,
        session: &SessionKey,
        request: &BindRequest,
    ) -> allot_client::Result<()> {
        (*self).bind(id, session, request)
    }

    fn end_call(&self, request: &CallEndedRequest) -> allot_client::Result<()> {
        (*self).end_call(request)
    }

    fn not_started(&self, request: &CallNotStartedRequest) -> allot_client::Result<()> {
        (*self).not_started(request)
    }

    fn stopped(&self, request: &StopRequest) -> allot_client::Result<()> {
        (*self).stopped(request)
    }

    fn notices(&self, session: &SessionKey) -> allot_client::Result<Vec<SessionNotice>> {
        (*self).notices(session)
    }

    fn mark_delivered(&self, id: NoticeId, session: &SessionKey) -> allot_client::Result<bool> {
        (*self).mark_delivered(id, session)
    }
}

fn down() -> ClientError {
    ClientError::Unreachable {
        url: "http://127.0.0.1:47823".into(),
        reason: "connection refused".into(),
    }
}

/// A connect that fails as if allotd were not running.
pub fn unreachable() -> allot_client::Result<FakeDaemon> {
    Err(down())
}

/// A connect that must not happen.
pub fn never() -> allot_client::Result<FakeDaemon> {
    panic!("this payload must not reach the daemon");
}

pub fn lease(id: i64, state: LeaseState, profile: JobProfile) -> Lease {
    Lease {
        id: LeaseId(id),
        holder: Holder {
            session: SessionKey(FIXTURE_SESSION.into()),
            pid: 4_242,
            pid_start_time: 1,
        },
        kind: LeaseKind::Normal,
        state,
        class: None,
        profile,
        label: format!("job {id}"),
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

pub fn cpu() -> JobProfile {
    JobProfile {
        cores: 8.0,
        ram_mb: 4_096,
        gpu_pct: 0.0,
        vram_mb: 0,
        est_secs: 300,
    }
}

pub fn gpu() -> JobProfile {
    JobProfile {
        cores: 0.0,
        ram_mb: 2_048,
        gpu_pct: 0.0,
        vram_mb: 6_144,
        est_secs: 600,
    }
}

/// When the sample notices were raised.
pub const NOTICE_AT_MS: i64 = 1_793_000_090_000;

/// Notice `id` of the kill or removal of lease `id`, for `cargo build` in the fixture session.
pub fn notice(id: i64, cause: EndCause, tool_use_id: Option<&str>) -> SessionNotice {
    SessionNotice {
        id: NoticeId(id),
        session: SessionKey(FIXTURE_SESSION.into()),
        kind: NoticeKind::of_end(cause).expect("a kill or removal"),
        at_ms: NOTICE_AT_MS,
        delivered_at_ms: None,
        lease: Some(NoticeLease {
            lease_id: LeaseId(id),
            command: "cargo build".into(),
            tool_use_id: tool_use_id.map(str::to_owned),
        }),
        load: None,
        resize: None,
    }
}

/// Notice `id` that allotd lowered lease `lease` (`cargo build`) from 8 to 3.5 cores after it
/// measured 2.6, raised at [`NOTICE_AT_MS`].
pub fn resized_notice(id: i64, lease: i64) -> SessionNotice {
    SessionNotice {
        id: NoticeId(id),
        session: SessionKey(FIXTURE_SESSION.into()),
        kind: NoticeKind::Resized,
        at_ms: NOTICE_AT_MS,
        delivered_at_ms: None,
        lease: Some(NoticeLease {
            lease_id: LeaseId(lease),
            command: "cargo build".into(),
            tool_use_id: Some("toolu_build".into()),
        }),
        load: None,
        resize: Some(LeaseResize {
            at_ms: NOTICE_AT_MS,
            from_cores: 8.0,
            to_cores: 3.5,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: Some(2.6),
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        }),
    }
}

/// Notice `id` that the fixture session kept 3.46 cores busy with no lease for 75 s, raised at
/// [`NOTICE_AT_MS`], with `python.exe` its busiest process when `busiest` is set.
pub fn unleased_notice(id: i64, busiest: bool) -> SessionNotice {
    SessionNotice {
        id: NoticeId(id),
        session: SessionKey(FIXTURE_SESSION.into()),
        kind: NoticeKind::UnleasedLoad,
        at_ms: NOTICE_AT_MS,
        delivered_at_ms: None,
        lease: None,
        load: Some(UnleasedLoad {
            since_ms: NOTICE_AT_MS - 75_000,
            cores: 3.46,
            busiest: busiest.then(|| JobProcess {
                pid: 4_120,
                name: "python.exe".into(),
                exe: None,
                bound: false,
            }),
        }),
        resize: None,
    }
}
