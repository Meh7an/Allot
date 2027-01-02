//! The lease ledger: the queue, grants, heartbeats, and reaping.
//!
//! Pure and deterministic: every call takes the current time, nothing touches the OS or the
//! database. The caller persists the [`Transition`]s it returns.
//!
//! The queue is first in, first out with EASY backfill. When the oldest waiting lease (the
//! head) does not fit, the ledger works out when it will, from the expected ends of the
//! running leases. A later request may start before it only if it fits now and either ends
//! by then or leaves the head enough room at that time.
//!
//! A normal lease with a minimum shrinks to fit: when its cores are not all free it starts on
//! what is, down to its `min_cores`, and holds only those. Its RAM shrinks the same way, down to
//! its `min_ram_mb`, when the request, class or preset named one. The head waits only until its
//! minimums fit, and a backfilled lease that would still run then may take only what the head
//! leaves. Benchmarks and leases from before minimums were recorded never shrink; GPU and VRAM
//! never do.
//!
//! A running normal lease with a minimum may also be resized: lowered to what it measures by
//! [`crate::resize`], never below its `min_cores`, so the room it gave back goes to the queue on
//! the next tick; or grown back toward the cores and RAM it asked for when it uses more than it
//! holds, into room free now that the queue head does not wait for ([`Ledger::resize`]).
//! Benchmarks are never resized.
//!
//! A benchmark drains the machine and then runs alone, with two exceptions for normal leases.
//! A low-impact one ([`JobProfile::is_low_impact`]) runs beside a benchmark at any stage and
//! never counts toward its drain. A quick one ([`JobProfile::is_quick`]) may start while a
//! waiting benchmark still drains longer leases, so it ends before the drain does.
//!
//! An automatic lease, taken by the hook for one tool call, is granted like any other, but is tied
//! to that call at its grant and needs no heartbeat while active: the caller ends it when
//! [`Ledger::observe_calls`] or a hook's report says so ([`crate::automatic`]).

use allot_shared::{
    api::{BenchmarkProgress, REASON_BEYOND_LEASES, Verdict},
    config::Config,
    types::{
        EndCause, EnforcedLimits, Holder, IsolationKind, JobProfile, Lease, LeaseBinding, LeaseId,
        LeaseIsolation, LeaseKind, LeaseResize, LeaseState, ResizeCause, ResizeHold, SessionKey,
        Snapshot,
    },
};

use crate::{
    admission::{self, Extra, Minimum, RAM_STEP_MB, RamBudget, Room, Rooms, Running},
    automatic::{CallChanges, Calls},
    benchmark::{Quiet, QuietLimits, QuietWindow},
    meter::{MeteredRun, RunMeter, ScopeUsage},
    process::ProcessTable,
};

/// Why a [`RamBudget::RamOnly`] job waits while builds of its size may start.
const REASON_MEMORY_PRESSURE: &str = "macOS memory pressure is at warning: until it falls, all \
     memory in use counts as taken for GPU jobs and benchmarks";

/// The config values the ledger works with, with times in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedgerSettings {
    /// Share of every resource never handed out.
    pub headroom_pct: f32,
    /// A lease without a heartbeat for this long expires.
    pub heartbeat_ttl_ms: i64,
    /// When a drained machine is quiet enough for a benchmark.
    pub quiet: QuietLimits,
}

impl LedgerSettings {
    /// Takes the admission, benchmark, and lease sections of `config`.
    pub fn from_config(config: &Config) -> Self {
        Self {
            headroom_pct: config.admission.headroom_pct,
            heartbeat_ttl_ms: secs_to_ms(config.leases.heartbeat_ttl_secs),
            quiet: QuietLimits {
                cpu_pct: config.benchmark.quiet_cpu_pct,
                gpu_pct: config.benchmark.quiet_gpu_pct,
                window_ms: secs_to_ms(config.benchmark.quiet_secs),
                max_wait_ms: secs_to_ms(config.benchmark.max_quiet_wait_secs),
            },
        }
    }
}

// Tolerance for float sizes, so a lease grown to its current size counts as not grown.
const EPSILON: f64 = 1e-6;

fn secs_to_ms(secs: u64) -> i64 {
    i64::try_from(secs.saturating_mul(1_000)).unwrap_or(i64::MAX)
}

/// Whether the process holding a lease is still running.
pub trait ProcessLiveness {
    /// `true` when a process with the holder's PID and start time exists.
    fn is_alive(&self, holder: &Holder) -> bool;

    /// Whether what [`ProcessLiveness::is_alive`] reads was taken after `at_ms`. A holder was
    /// running when it made its request, so a reading from before the request cannot show it
    /// has exited: it may only predate the holder. Always `true` unless the reading is dated.
    fn covers(&self, at_ms: i64) -> bool {
        let _ = at_ms;
        true
    }
}

/// A state change the caller must persist.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// The lease that changed.
    pub id: LeaseId,
    /// Its new state.
    pub to: LeaseState,
    /// Why, for the audit trail.
    pub reason: String,
    /// The profile a grant shrank the lease to; `None` when it keeps all it asked for.
    pub shrunk_to: Option<JobProfile>,
    /// The report of its tool call that the grant of an automatic lease came with; `None` for
    /// any other transition.
    pub call: Option<LeaseBinding>,
}

/// Requests the ledger refuses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LedgerError {
    /// No tracked lease has this ID; it may have ended already.
    #[error("lease {} is not tracked", .0.0)]
    NotFound(LeaseId),
    /// The lease belongs to another session.
    #[error("lease {} belongs to another session", .0.0)]
    NotOwner(LeaseId),
    /// Only queued leases can be enqueued.
    #[error("lease {} is not queued", .0.0)]
    NotQueued(LeaseId),
    /// Only active leases run commands.
    #[error("lease {} is not active", .0.0)]
    NotActive(LeaseId),
    /// A lease with this ID is already tracked.
    #[error("lease {} is already tracked", .0.0)]
    AlreadyTracked(LeaseId),
    /// Only queued and active leases can be restored.
    #[error("lease {} has already ended", .0.0)]
    Ended(LeaseId),
    /// The lease is a benchmark, has no minimum, or the size is below its minimum or equal to
    /// its reservation.
    #[error("lease {} cannot be resized to that size", .0.0)]
    NotResizable(LeaseId),
    /// The lease is automatic, and is for another tool call.
    #[error("lease {} was taken automatically and covers only its own tool call", .0.0)]
    OtherCall(LeaseId),
}

/// A lease its holder ended, with what it measured while it was active.
#[derive(Debug, Clone, PartialEq)]
pub struct Released {
    /// The lease in its final state.
    pub lease: Lease,
    /// Holder usage and noise of the run; `None` for a lease released while queued and when
    /// no sample arrived while it was active.
    pub run: Option<MeteredRun>,
}

/// The cores and RAM a resize goes to or was measured at; `None` is a resource it leaves alone
/// or did not measure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// Logical cores.
    pub cores: Option<f32>,
    /// Physical memory.
    pub ram_mb: Option<u64>,
}

/// What a running lease may grow by.
#[derive(Debug, Clone, Copy)]
struct GrowthRoom {
    cores: f64,
    ram_mb: f64,
}

/// Queued and active leases, in the order they were enqueued.
#[derive(Debug, Clone)]
pub struct Ledger {
    settings: LedgerSettings,
    leases: Vec<Lease>,
    quiet: QuietWindow,
    /// One per active lease.
    meters: Vec<RunMeter>,
    /// One per automatic lease.
    calls: Calls,
}

#[derive(Debug, Clone)]
struct Candidate<'a> {
    /// The queued lease, or `None` for a request not stored yet.
    id: Option<LeaseId>,
    /// The profile asked for.
    profile: &'a JobProfile,
    /// Cores declared before history lowered them, held for a while after the grant.
    declared_cores: Option<f32>,
    /// The least it may start with.
    minimum: Minimum,
    kind: LeaseKind,
    label: String,
    requested_at_ms: i64,
}

#[derive(Debug, Default)]
struct Decision {
    /// What the candidate is granted, possibly shrunk; `None` while it waits.
    grant: Option<JobProfile>,
    reasons: Vec<String>,
    /// Where a waiting benchmark stands.
    progress: Option<BenchmarkProgress>,
    /// The quiet check a benchmark candidate passed or failed.
    quiet: Option<Quiet>,
}

/// What the first blocked candidate of a pass protects from later ones.
#[derive(Debug)]
enum Hold {
    Free,
    /// A normal head that fits at `at_ms`, with `spare` room left beside it then.
    Shadow {
        label: String,
        at_ms: i64,
        spare: Room,
    },
    /// A benchmark head: the machine must drain, so nothing else starts.
    Exclusive(String),
}

#[derive(Debug)]
struct Pass {
    rooms: Rooms,
    running: Vec<Running>,
    /// Active leases a benchmark waits for: all but the low-impact ones.
    draining: usize,
    /// Active leases that are neither low-impact nor quick; a quick lease starts beside a
    /// waiting benchmark only while one of these keeps it waiting anyway.
    long: usize,
    exclusive: Option<String>,
    hold: Hold,
}

impl Ledger {
    /// An empty ledger.
    pub fn new(settings: LedgerSettings) -> Self {
        Self {
            settings,
            leases: Vec::new(),
            quiet: QuietWindow::default(),
            meters: Vec::new(),
            calls: Calls::default(),
        }
    }

    /// Queued and active leases, oldest first.
    pub fn leases(&self) -> &[Lease] {
        &self.leases
    }

    /// Whether the machine was quiet when the active benchmark lease `id` was granted;
    /// `false` means it was granted anyway after the longest quiet wait. `None` for other
    /// leases and for a lease restored after a restart, which has no run meter.
    pub fn quiet_at_start(&self, id: LeaseId) -> Option<bool> {
        let lease = self.leases.iter().find(|lease| lease.id == id)?;
        if lease.kind != LeaseKind::BenchmarkExclusive {
            return None;
        }
        self.meters
            .iter()
            .find(|meter| meter.lease_id() == id)
            .map(RunMeter::quiet_at_start)
    }

    /// Adds a newly stored lease to the back of the queue. It is granted on a later
    /// [`Ledger::tick`].
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotQueued`] when the lease is not `Queued`, and
    /// [`LedgerError::AlreadyTracked`] when its ID is already in the ledger.
    pub fn enqueue(&mut self, lease: Lease) -> Result<(), LedgerError> {
        if lease.state != LeaseState::Queued {
            return Err(LedgerError::NotQueued(lease.id));
        }
        if self.leases.iter().any(|tracked| tracked.id == lease.id) {
            return Err(LedgerError::AlreadyTracked(lease.id));
        }
        self.calls.track(&lease);
        self.leases.push(lease);
        Ok(())
    }

    /// Tracks a lease that a previous daemon run left queued or active, in its state and at
    /// the back of the queue, so restore leases oldest first. Its heartbeat deadline moves to
    /// at least one TTL from `now_ms`, which gives the holder time to reach the new daemon; a
    /// dead holder is reaped on the next tick. An active lease gets no meter: the samples from
    /// before the restart are gone, so its run is not recorded. A queued automatic lease lost the
    /// hook that waited for it, so it is open to the next call that claims it.
    ///
    /// # Errors
    ///
    /// [`LedgerError::Ended`] when the lease is neither queued nor active, and
    /// [`LedgerError::AlreadyTracked`] when its ID is already in the ledger.
    pub fn restore(&mut self, mut lease: Lease, now_ms: i64) -> Result<&Lease, LedgerError> {
        if !matches!(lease.state, LeaseState::Queued | LeaseState::Active) {
            return Err(LedgerError::Ended(lease.id));
        }
        if self.leases.iter().any(|tracked| tracked.id == lease.id) {
            return Err(LedgerError::AlreadyTracked(lease.id));
        }
        let fresh_deadline = now_ms.saturating_add(self.settings.heartbeat_ttl_ms);
        lease.expires_at_ms = lease.expires_at_ms.max(fresh_deadline);
        self.calls.restore(&lease, now_ms);
        self.leases.push(lease);
        Ok(&self.leases[self.leases.len() - 1])
    }

    /// Replaces the settings after a config reload. Deadlines already set keep their old TTL
    /// until the next heartbeat.
    pub fn set_settings(&mut self, settings: LedgerSettings) {
        self.settings = settings;
    }

    /// Moves a lease's heartbeat deadline to one TTL from `now_ms`.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`] or [`LedgerError::NotOwner`].
    pub fn heartbeat(
        &mut self,
        id: LeaseId,
        session: &SessionKey,
        now_ms: i64,
    ) -> Result<&Lease, LedgerError> {
        let index = self.owned_index(id, session)?;
        let lease = &mut self.leases[index];
        lease.expires_at_ms = now_ms.saturating_add(self.settings.heartbeat_ttl_ms);
        Ok(lease)
    }

    /// Records a command an active lease covers, beside those reported earlier. A report for
    /// the same tool call replaces its earlier one.
    ///
    /// An automatic lease covers one call only. A report of that call changes nothing, and one of
    /// another call is taken only while the lease waits for a call to claim it, which
    /// [`Ledger::hand_over`] explains; the lease is then that call's.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`], [`LedgerError::NotOwner`], [`LedgerError::NotActive`], or
    /// [`LedgerError::OtherCall`] for an automatic lease and a guard or a call it is not for.
    pub fn bind(
        &mut self,
        id: LeaseId,
        session: &SessionKey,
        binding: LeaseBinding,
    ) -> Result<&Lease, LedgerError> {
        let index = self.owned_index(id, session)?;
        let lease = &mut self.leases[index];
        if lease.state != LeaseState::Active {
            return Err(LedgerError::NotActive(id));
        }
        if let Some(call) = &mut lease.automatic {
            let unclaimed = self.calls.is_unclaimed(id);
            if binding.guard || (!unclaimed && call.tool_use_id != binding.tool_use_id) {
                return Err(LedgerError::OtherCall(id));
            }
            if unclaimed {
                call.tool_use_id.clone_from(&binding.tool_use_id);
                lease.bindings = vec![binding];
                follow_tree(lease);
                self.calls.claim(id);
            }
            return Ok(lease);
        }
        match lease
            .bindings
            .iter_mut()
            .find(|bound| bound.tool_use_id == binding.tool_use_id)
        {
            Some(bound) => *bound = binding,
            None => lease.bindings.push(binding),
        }
        follow_tree(lease);
        Ok(lease)
    }

    /// Leaves the queued automatic lease `id` to whichever tool call claims it, for when the
    /// hook stops waiting and blocks its call. Claude then waits for the lease itself and runs the
    /// command again, as another call. Returns `false`, changing nothing, when the lease is not
    /// queued any more: it was granted in time, or has ended.
    pub fn hand_over(&mut self, id: LeaseId) -> bool {
        let queued = self
            .leases
            .iter()
            .any(|lease| lease.id == id && lease.state == LeaseState::Queued);
        if queued {
            self.calls.hand_over(id);
        }
        queued
    }

    /// The active automatic lease of `session` for the tool call `tool_use_id`, to end now that
    /// the call is over.
    pub fn lease_of_call(&self, session: &SessionKey, tool_use_id: &str) -> Option<LeaseId> {
        self.calls.lease_of(&self.leases, session, tool_use_id)
    }

    /// Records that the tool call `tool_use_id` of `session` left its command running as the
    /// background task `task_id`, so its automatic lease stays until that command is over.
    /// Returns the lease, or `None` when no active automatic lease is for the call.
    pub fn call_left_running(
        &mut self,
        session: &SessionKey,
        tool_use_id: &str,
        task_id: &str,
        now_ms: i64,
    ) -> Option<&Lease> {
        let id = self.lease_of_call(session, tool_use_id)?;
        let lease = self.leases.iter_mut().find(|lease| lease.id == id)?;
        lease.automatic.as_mut()?.background_task_id = Some(task_id.to_owned());
        // What looked like its command before may have been another's.
        for binding in &mut lease.bindings {
            binding.root = None;
        }
        self.calls.left_running(id, now_ms);
        Some(lease)
    }

    /// Records that the tool call `tool_use_id` of `session` never started its command, and
    /// returns its automatic lease when that ends at once.
    pub fn call_not_started(
        &mut self,
        session: &SessionKey,
        tool_use_id: &str,
        now_ms: i64,
    ) -> Option<LeaseId> {
        let id = self.lease_of_call(session, tool_use_id)?;
        self.calls.never_started(id, now_ms).then_some(id)
    }

    /// Records that the user interrupted `session`. The automatic leases this ends come with a
    /// later [`Ledger::observe_calls`].
    pub fn interrupted(&mut self, session: &SessionKey, now_ms: i64) {
        self.calls.interrupted(&self.leases, session, now_ms);
    }

    /// Records that a turn of `session`, or of its subagent `agent_id`, ended with the background
    /// tasks `tasks` still running. The automatic leases this ends come with a later
    /// [`Ledger::observe_calls`].
    pub fn turn_ended(
        &mut self,
        session: &SessionKey,
        agent_id: Option<&str>,
        tasks: &[String],
        now_ms: i64,
    ) {
        self.calls
            .turn_ended(&self.leases, session, agent_id, tasks, now_ms);
    }

    /// Looks for the commands of the active automatic leases in `table`, puts the root processes
    /// it finds on them, and says which leases the caller should [`Ledger::end`].
    pub fn observe_calls(&mut self, table: &ProcessTable, now_ms: i64) -> CallChanges {
        let changes = self.calls.observe(&self.leases, table, now_ms);
        for (id, root) in &changes.roots {
            let report = self
                .leases
                .iter_mut()
                .find(|lease| lease.id == *id)
                .and_then(|lease| lease.bindings.first_mut());
            if let Some(report) = report {
                report.root = *root;
            }
        }
        changes
    }

    /// The active automatic leases that keep their reservation while their session is idle: their
    /// command may wait for a permission, or is known to run.
    pub fn held_while_idle(&self) -> Vec<LeaseId> {
        self.active()
            .iter()
            .map(|lease| lease.id)
            .filter(|&id| self.calls.holds_while_idle(id))
            .collect()
    }

    /// When the command of the automatic lease `id` started, as far as a sample saw it, in
    /// milliseconds since the Unix epoch. Read it before the lease ends.
    pub fn command_start_ms(&self, id: LeaseId) -> Option<i64> {
        self.calls.command_start_ms(id)
    }

    /// Marks the reports of the tool call `tool_use_id` on `session`'s active leases as ended.
    /// An automatic lease ends with its call instead, see [`Ledger::lease_of_call`].
    pub fn end_call(&mut self, session: &SessionKey, tool_use_id: &str) {
        let held = self.leases.iter_mut().filter(|lease| {
            lease.state == LeaseState::Active
                && lease.automatic.is_none()
                && lease.holder.session == *session
        });
        for binding in held.flat_map(|lease| &mut lease.bindings) {
            if binding.tool_use_id == tool_use_id && !binding.guard {
                binding.ended = true;
            }
        }
    }

    /// Replaces the bindings of an active lease with `bindings`: the roots a sample found for
    /// them, without the commands that ended.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`] or [`LedgerError::NotActive`].
    pub fn set_bindings(
        &mut self,
        id: LeaseId,
        bindings: Vec<LeaseBinding>,
    ) -> Result<&Lease, LedgerError> {
        let index = self.index(id)?;
        let lease = &mut self.leases[index];
        if lease.state != LeaseState::Active {
            return Err(LedgerError::NotActive(id));
        }
        lease.bindings = bindings;
        Ok(lease)
    }

    /// Records how an active lease's command is isolated, once its cgroup exists or was found
    /// again after a restart. Later bindings keep it.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`] or [`LedgerError::NotActive`].
    pub fn set_isolation(
        &mut self,
        id: LeaseId,
        isolation: LeaseIsolation,
    ) -> Result<&Lease, LedgerError> {
        let index = self.index(id)?;
        let lease = &mut self.leases[index];
        if lease.state != LeaseState::Active {
            return Err(LedgerError::NotActive(id));
        }
        lease.isolation = Some(isolation);
        Ok(lease)
    }

    /// Resizes the active lease `id` toward `to` for what it `measured`, as [`crate::resize`]
    /// proposes, and returns the record to persist, or `None` when its size stays. Its asked and
    /// minimum sizes stay as they were; the next tick sees the new size.
    ///
    /// A resource `to` puts below the reservation goes there at once. One it puts above grows as
    /// far as the room allows, never past what the lease asked for: it takes what its session
    /// already uses beyond its reservation, which admission counts already, and of the rest only
    /// what is free now once each queued lease that may start has its share. When it still runs
    /// at the time the queue head is planned to start, it takes no more than the head leaves
    /// then, as a backfilled lease may; a lease past its expected end is taken to run on. What
    /// the room limits is rounded down as a shrunk grant is.
    ///
    /// One record carries both resources. Its cause is [`ResizeCause::MeasuredAbove`] when
    /// either grew, else [`ResizeCause::MeasuredBelow`].
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`], [`LedgerError::NotActive`], or
    /// [`LedgerError::NotResizable`] for a benchmark, a lease with no minimum, or a size below
    /// its minimum.
    pub fn resize(
        &mut self,
        id: LeaseId,
        to: &Size,
        measured: &Size,
        snapshot: &Snapshot,
        now_ms: i64,
    ) -> Result<Option<LeaseResize>, LedgerError> {
        let lease = self.tracked(id)?;
        let (asked, held) = (lease.asked_profile(), lease.profile);
        let to = Size {
            cores: to.cores.map(|cores| cores.min(asked.cores.max(held.cores))),
            ram_mb: to.ram_mb.map(|mb| mb.min(asked.ram_mb.max(held.ram_mb))),
        };
        self.resize_to(id, &to, None, measured, snapshot, now_ms)
    }

    /// [`Ledger::resize`] for an answer to a resize, recorded with its `cause`: it may grow the
    /// lease past what it asked for, into the same room.
    ///
    /// # Errors
    ///
    /// As [`Ledger::resize`].
    pub fn resize_for_answer(
        &mut self,
        id: LeaseId,
        to: &Size,
        cause: ResizeCause,
        snapshot: &Snapshot,
        now_ms: i64,
    ) -> Result<Option<LeaseResize>, LedgerError> {
        self.resize_to(id, to, Some(cause), &Size::default(), snapshot, now_ms)
    }

    /// Resizes the active lease `id` toward `to` as far as the room allows; without a `cause`
    /// the record names the measurement that moved it.
    fn resize_to(
        &mut self,
        id: LeaseId,
        to: &Size,
        cause: Option<ResizeCause>,
        measured: &Size,
        snapshot: &Snapshot,
        now_ms: i64,
    ) -> Result<Option<LeaseResize>, LedgerError> {
        let index = self.index(id)?;
        let lease = &mut self.leases[index];
        if lease.state != LeaseState::Active {
            return Err(LedgerError::NotActive(id));
        }
        let from = lease.profile;
        let cores = to
            .cores
            .filter(|cores| (f64::from(*cores) - f64::from(from.cores)).abs() > EPSILON)
            .unwrap_or(from.cores);
        let ram_mb = to.ram_mb.unwrap_or(from.ram_mb);
        let allowed = lease.kind == LeaseKind::Normal
            && lease
                .min_cores
                .is_some_and(|min_cores| to.cores.is_none() || cores >= min_cores)
            && (to.ram_mb.is_none() || ram_mb >= lease.min_ram_mb.unwrap_or(0));
        if !allowed {
            return Err(LedgerError::NotResizable(id));
        }

        // Lowered before the room is measured, so one resource does not grow into room that a
        // queued lease can start in once the other is lowered.
        lease.profile.cores = from.cores.min(cores);
        lease.profile.ram_mb = from.ram_mb.min(ram_mb);
        if cores > from.cores || ram_mb > from.ram_mb {
            let room = self.growth_room(&self.leases[index], snapshot, now_ms);
            let profile = &mut self.leases[index].profile;
            if cores > from.cores {
                profile.cores = grown_cores(from.cores, cores, room.cores);
            }
            if ram_mb > from.ram_mb {
                profile.ram_mb = grown_ram(from.ram_mb, ram_mb, room.ram_mb);
            }
        }

        let lease = &mut self.leases[index];
        let held = lease.profile;
        let cores_changed = held.cores.to_bits() != from.cores.to_bits();
        let ram_changed = held.ram_mb != from.ram_mb;
        if !cores_changed && !ram_changed {
            return Ok(None);
        }
        let grew = held.cores > from.cores || held.ram_mb > from.ram_mb;
        let resize = LeaseResize {
            at_ms: now_ms,
            from_cores: from.cores,
            to_cores: held.cores,
            cause: cause.unwrap_or(if grew {
                ResizeCause::MeasuredAbove
            } else {
                ResizeCause::MeasuredBelow
            }),
            measured_cores: measured.cores.filter(|_| cores_changed),
            from_ram_mb: ram_changed.then_some(from.ram_mb),
            to_ram_mb: ram_changed.then_some(held.ram_mb),
            measured_ram_mb: measured.ram_mb.filter(|_| ram_changed),
        };
        lease.resizes.push(resize);
        Ok(Some(resize))
    }

    /// Puts `hold` on the active lease `id`, which the resize watch then follows, and returns
    /// the lease.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`] or [`LedgerError::NotActive`].
    pub fn hold(&mut self, id: LeaseId, hold: ResizeHold) -> Result<&Lease, LedgerError> {
        let index = self.index(id)?;
        let lease = &mut self.leases[index];
        if lease.state != LeaseState::Active {
            return Err(LedgerError::NotActive(id));
        }
        lease.resize_hold = Some(hold);
        Ok(lease)
    }

    /// What the active `lease` may grow by now, per [`Ledger::resize`].
    fn growth_room(&self, lease: &Lease, snapshot: &Snapshot, now_ms: i64) -> GrowthRoom {
        let active = self.active();
        let budget = RamBudget::of(lease.kind, &lease.profile);
        let own = active
            .iter()
            .position(|other| other.id == lease.id)
            .and_then(|at| {
                admission::extras_for(budget, snapshot, &active)
                    .get(at)
                    .copied()
            })
            .unwrap_or_default();
        let (_, pass) = self.plan_pass(snapshot, now_ms, &self.queued_candidates());
        let room = pass.rooms.of_budget(budget);
        let mut free = GrowthRoom {
            cores: room.cores.max(0.0),
            ram_mb: room.ram_mb.max(0.0),
        };
        if let Hold::Shadow { at_ms, spare, .. } = &pass.hold {
            let ends_ms = Running::of(lease).end_ms;
            if ends_ms <= now_ms || ends_ms > *at_ms {
                free.cores = free.cores.min(spare.cores.max(0.0));
                free.ram_mb = free.ram_mb.min(spare.ram_mb.max(0.0));
            }
        }
        GrowthRoom {
            cores: own.overrun_cores + free.cores,
            ram_mb: own.overrun_ram_mb + free.ram_mb,
        }
    }

    /// Hands the usage of active leases' cgroups to their meters, for the next sample they
    /// observe. Leases without a meter are skipped.
    pub fn observe_scopes(&mut self, usages: &[(LeaseId, ScopeUsage)]) {
        for (id, usage) in usages {
            if let Some(meter) = self.meters.iter_mut().find(|meter| meter.lease_id() == *id) {
                meter.observe_scope(*usage);
            }
        }
    }

    /// Ends a queued or active lease at its holder's request and stops tracking it.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`] or [`LedgerError::NotOwner`].
    pub fn release(
        &mut self,
        id: LeaseId,
        session: &SessionKey,
        now_ms: i64,
    ) -> Result<Released, LedgerError> {
        let index = self.owned_index(id, session)?;
        Ok(self.remove(index, LeaseState::Released, None, now_ms))
    }

    /// Ends a queued or active lease for `cause` and stops tracking it, whichever session
    /// holds it: kills and removals come from the user, not from the holder. The lease ends
    /// in [`EndCause::ended_state`] with `cause` recorded.
    ///
    /// # Errors
    ///
    /// [`LedgerError::NotFound`].
    pub fn end(
        &mut self,
        id: LeaseId,
        cause: EndCause,
        now_ms: i64,
    ) -> Result<Released, LedgerError> {
        let index = self.index(id)?;
        Ok(self.remove(index, cause.ended_state(), Some(cause), now_ms))
    }

    /// Expires leases whose holder died or whose heartbeat stopped, feeds `snapshot` to the
    /// quiet window and to the meters of active leases, and grants every queued lease that
    /// may start now.
    pub fn tick(
        &mut self,
        now_ms: i64,
        snapshot: &Snapshot,
        liveness: &dyn ProcessLiveness,
    ) -> Vec<Transition> {
        let mut transitions = self.reap(now_ms, liveness);
        let drained = self
            .active()
            .iter()
            .all(|lease| is_low_impact(lease.kind, &lease.asked_profile()));
        self.quiet
            .observe(now_ms, snapshot, drained, self.settings.quiet.window_ms);
        for meter in &mut self.meters {
            meter.observe(snapshot);
        }

        let candidates = self.queued_candidates();
        let decisions = self.plan(snapshot, now_ms, &candidates);
        let granted: Vec<(LeaseId, JobProfile, Option<Quiet>)> = self
            .leases
            .iter()
            .filter(|lease| lease.state == LeaseState::Queued)
            .zip(decisions)
            .filter_map(|(lease, decision)| {
                decision
                    .grant
                    .map(|profile| (lease.id, profile, decision.quiet))
            })
            .collect();

        for (id, profile, quiet) in granted {
            let Some(lease) = self.leases.iter_mut().find(|lease| lease.id == id) else {
                continue;
            };
            let note = shrink_note(&profile, &lease.asked_profile());
            lease.state = LeaseState::Active;
            lease.granted_at_ms = Some(now_ms);
            lease.profile = profile;
            let call = lease
                .automatic
                .as_ref()
                .filter(|_| !self.calls.is_unclaimed(id))
                .map(|call| LeaseBinding::of_call(&call.tool_use_id, now_ms));
            if let Some(call) = &call {
                lease.bindings = vec![call.clone()];
                follow_tree(lease);
            }
            let is_benchmark = lease.kind == LeaseKind::BenchmarkExclusive;
            let quiet_at_start = matches!(quiet, Some(Quiet::Quiet(_)));
            self.meters.push(RunMeter::start(
                id,
                lease.holder.session.clone(),
                quiet_at_start,
                snapshot,
            ));
            let reason = if is_benchmark {
                grant_reason(&self.settings.quiet, quiet)
            } else {
                note.clone().unwrap_or_else(|| "granted".to_owned())
            };
            transitions.push(Transition {
                id,
                to: LeaseState::Active,
                reason,
                shrunk_to: note.map(|_| profile),
                call,
            });
        }
        self.mark_overlaps();
        transitions
    }

    /// The most a single request could get once every active lease ended: usable capacity
    /// minus the background load. Its RAM is the [`RamBudget::MaySwap`] budget, so a size capped
    /// at it does not depend on memory pressure that may soon pass.
    pub fn ceiling(&self, snapshot: &Snapshot) -> Room {
        self.ceilings_with(snapshot, self.settings.headroom_pct)
            .may_swap
    }

    /// What is free for new leases now, beside the active ones, if `headroom_pct` were the
    /// headroom.
    pub fn rooms_with(&self, snapshot: &Snapshot, headroom_pct: f32) -> Rooms {
        Rooms::measure(snapshot, &self.active(), headroom_pct)
    }

    /// The most a single request of each [`RamBudget`] could get once every active lease ended,
    /// if `headroom_pct` were the headroom.
    pub fn ceilings_with(&self, snapshot: &Snapshot, headroom_pct: f32) -> Rooms {
        Rooms::ceiling(snapshot, &self.active(), headroom_pct)
    }

    /// Whether a new request for `profile` would start now if it joined the back of the
    /// queue, with the reasons when it would not. A request that would start with fewer
    /// cores or less RAM than `profile` asks for, down to `min_cores` and `min_ram_mb`, says how
    /// much; without a minimum a resource fits whole.
    ///
    /// The wait estimate assumes active leases end when expected. It is `None` when the wait
    /// depends on the queue rather than on resources, or the request can never fit.
    pub fn can_fit(
        &self,
        profile: &JobProfile,
        min_cores: Option<f32>,
        min_ram_mb: Option<u64>,
        kind: LeaseKind,
        snapshot: &Snapshot,
        now_ms: i64,
    ) -> Verdict {
        let minimum = Minimum::of(kind, profile, min_cores, min_ram_mb);
        let mut candidates = self.queued_candidates();
        let queued_ahead = candidates.len();
        candidates.push(Candidate {
            id: None,
            profile,
            declared_cores: None,
            minimum,
            kind,
            label: "this request".to_owned(),
            requested_at_ms: now_ms,
        });
        let decision = self
            .plan(snapshot, now_ms, &candidates)
            .pop()
            .unwrap_or_default();
        let mut reasons = decision.reasons;
        if let Some(granted) = decision.grant {
            reasons.extend(shrink_note(&granted, profile).map(|note| format!("would be {note}")));
            return fitting(reasons);
        }
        if queued_ahead > 0 {
            reasons.push(format!("{queued_ahead} lease(s) queued ahead"));
        }
        Verdict {
            fits: false,
            reasons,
            wait_estimate_secs: self
                .wait_estimate(profile, &minimum, kind, now_ms, snapshot, now_ms),
            benchmark: decision.progress,
        }
    }

    /// Whether the tracked lease `id` would start now, with the reasons it waits. An active
    /// lease always fits, and one whose grant shrank says so. `None` when the ledger does not
    /// track `id`.
    pub fn verdict_for(&self, id: LeaseId, snapshot: &Snapshot, now_ms: i64) -> Option<Verdict> {
        let lease = self.leases.iter().find(|lease| lease.id == id)?;
        if lease.state != LeaseState::Queued {
            let note = shrink_note(&lease.profile, &lease.asked_profile());
            return Some(fitting(note.into_iter().collect()));
        }
        let position = self
            .leases
            .iter()
            .filter(|lease| lease.state == LeaseState::Queued)
            .position(|lease| lease.id == id)?;
        let candidates = self.queued_candidates();
        let decision = self
            .plan(snapshot, now_ms, &candidates)
            .into_iter()
            .nth(position)?;
        let mut reasons = decision.reasons;
        if let Some(granted) = decision.grant {
            reasons.extend(
                shrink_note(&granted, &lease.profile).map(|note| format!("would be {note}")),
            );
            return Some(fitting(reasons));
        }
        if position > 0 {
            reasons.push(format!("{position} lease(s) queued ahead"));
        }
        let wait_estimate_secs = self.wait_estimate(
            &lease.profile,
            &lease_minimum(lease),
            lease.kind,
            lease.requested_at_ms,
            snapshot,
            now_ms,
        );
        Some(Verdict {
            fits: false,
            reasons,
            wait_estimate_secs,
            benchmark: decision.progress,
        })
    }

    fn index(&self, id: LeaseId) -> Result<usize, LedgerError> {
        self.leases
            .iter()
            .position(|lease| lease.id == id)
            .ok_or(LedgerError::NotFound(id))
    }

    fn tracked(&self, id: LeaseId) -> Result<&Lease, LedgerError> {
        self.index(id).map(|index| &self.leases[index])
    }

    fn owned_index(&self, id: LeaseId, session: &SessionKey) -> Result<usize, LedgerError> {
        let index = self.index(id)?;
        if &self.leases[index].holder.session != session {
            return Err(LedgerError::NotOwner(id));
        }
        Ok(index)
    }

    /// Stops tracking the lease at `index` and finishes its meter.
    fn remove(
        &mut self,
        index: usize,
        state: LeaseState,
        cause: Option<EndCause>,
        now_ms: i64,
    ) -> Released {
        let mut lease = self.leases.remove(index);
        lease.state = state;
        lease.end_cause = cause;
        lease.ended_at_ms = Some(now_ms);
        self.calls.retain(&self.leases);
        let run = self
            .meters
            .iter()
            .position(|meter| meter.lease_id() == lease.id)
            .and_then(|index| self.meters.remove(index).finish());
        Released { lease, run }
    }

    fn reap(&mut self, now_ms: i64, liveness: &dyn ProcessLiveness) -> Vec<Transition> {
        let ttl_secs = self.settings.heartbeat_ttl_ms / 1_000;
        let mut transitions = Vec::new();
        self.leases.retain(|lease| {
            let gone = !liveness.is_alive(&lease.holder) && liveness.covers(lease.requested_at_ms);
            let reason = if gone {
                "holder process exited".to_owned()
            } else if now_ms >= lease.expires_at_ms && !lives_without_heartbeat(lease) {
                format!("no heartbeat for {ttl_secs}s")
            } else {
                return true;
            };
            transitions.push(Transition {
                id: lease.id,
                to: LeaseState::Expired,
                reason,
                shrunk_to: None,
                call: None,
            });
            false
        });
        let leases = &self.leases;
        self.meters
            .retain(|meter| leases.iter().any(|lease| lease.id == meter.lease_id()));
        self.calls.retain(leases);
        transitions
    }

    /// Flags the meters of sessions that hold more than one active lease: their usage is
    /// measured per session, so it no longer belongs to one job.
    fn mark_overlaps(&mut self) {
        let active = self.active();
        let shared: Vec<SessionKey> = active
            .iter()
            .filter(|lease| {
                active
                    .iter()
                    .filter(|other| other.holder.session == lease.holder.session)
                    .count()
                    > 1
            })
            .map(|lease| lease.holder.session.clone())
            .collect();
        for meter in &mut self.meters {
            if shared.contains(meter.session()) {
                meter.mark_overlapped();
            }
        }
    }

    fn active(&self) -> Vec<&Lease> {
        self.leases
            .iter()
            .filter(|lease| lease.state == LeaseState::Active)
            .collect()
    }

    fn queued_candidates(&self) -> Vec<Candidate<'_>> {
        self.leases
            .iter()
            .filter(|lease| lease.state == LeaseState::Queued)
            .map(|lease| Candidate {
                id: Some(lease.id),
                profile: &lease.profile,
                declared_cores: lease.declared_cores,
                minimum: lease_minimum(lease),
                kind: lease.kind,
                label: format!("lease {}", lease.id.0),
                requested_at_ms: lease.requested_at_ms,
            })
            .collect()
    }

    /// Decides every candidate in order, as if each grant happened immediately.
    fn plan(
        &self,
        snapshot: &Snapshot,
        now_ms: i64,
        candidates: &[Candidate<'_>],
    ) -> Vec<Decision> {
        self.plan_pass(snapshot, now_ms, candidates).0
    }

    /// [`Ledger::plan`], with the pass as it stands after the last candidate: the room left
    /// and what the first blocked candidate holds.
    fn plan_pass(
        &self,
        snapshot: &Snapshot,
        now_ms: i64,
        candidates: &[Candidate<'_>],
    ) -> (Vec<Decision>, Pass) {
        let active = self.active();
        let mut pass = Pass {
            rooms: self.rooms_with(snapshot, self.settings.headroom_pct),
            running: admission::running(snapshot, &active),
            draining: active
                .iter()
                .filter(|lease| !is_low_impact(lease.kind, &lease.asked_profile()))
                .count(),
            long: active
                .iter()
                .filter(|lease| is_long(lease.kind, &lease.asked_profile()))
                .count(),
            exclusive: active
                .iter()
                .find(|lease| lease.kind == LeaseKind::BenchmarkExclusive)
                .map(|lease| format!("lease {}", lease.id.0)),
            hold: Hold::Free,
        };
        let decisions = candidates
            .iter()
            .map(|candidate| self.decide(candidate, &mut pass, now_ms))
            .collect();
        (decisions, pass)
    }

    fn decide(&self, candidate: &Candidate<'_>, pass: &mut Pass, now_ms: i64) -> Decision {
        let blocked = |reasons: Vec<String>| Decision {
            reasons,
            ..Decision::default()
        };
        let is_benchmark = candidate.kind == LeaseKind::BenchmarkExclusive;
        let low_impact = is_low_impact(candidate.kind, candidate.profile);
        let quick = !low_impact && !is_long(candidate.kind, candidate.profile);
        if let Some(holder) = &pass.exclusive
            && !low_impact
        {
            return blocked(vec![format!("benchmark {holder} holds the machine")]);
        }
        match &pass.hold {
            Hold::Exclusive(label) if !low_impact && !(quick && pass.long > 0) => {
                return blocked(vec![format!(
                    "benchmark {label} is waiting for the machine to drain"
                )]);
            }
            Hold::Shadow { label, .. } if is_benchmark => {
                return blocked(vec![format!("queued behind {label}")]);
            }
            _ => {}
        }

        let mut reasons = Vec::new();
        let mut progress = None;
        let mut quiet = None;
        if is_benchmark {
            if pass.draining > 0 {
                reasons.push(format!("{} other lease(s) still active", pass.draining));
                progress = Some(BenchmarkProgress::Draining {
                    active_leases: u32::try_from(pass.draining).unwrap_or(u32::MAX),
                });
            } else {
                let status =
                    self.quiet
                        .status(now_ms, candidate.requested_at_ms, &self.settings.quiet);
                if let Some((reason, waiting)) = quiet_wait(&self.settings.quiet, status) {
                    reasons.push(reason);
                    progress = Some(waiting);
                }
                quiet = Some(status);
            }
        }
        let budget = RamBudget::of(candidate.kind, candidate.profile);
        let room = pass.rooms.of_budget(budget);
        let fit = match room.fit(candidate.profile, &candidate.minimum) {
            Ok(granted) if reasons.is_empty() => Some(granted),
            Ok(_) => None,
            Err(shortfalls) => {
                reasons.extend(shortfalls);
                if pass
                    .rooms
                    .pressure_blocks(budget, candidate.profile, &candidate.minimum)
                {
                    reasons.push(REASON_MEMORY_PRESSURE.to_owned());
                }
                None
            }
        };

        if let Some(mut granted) = fit {
            if let Hold::Shadow {
                label,
                at_ms,
                spare,
            } = &mut pass.hold
            {
                let ends_ms = now_ms.saturating_add(admission::est_ms(&granted, candidate.profile));
                // A lease still running when the head starts may only take what the head
                // leaves; shrinking further only makes it end later, so this stays true.
                if ends_ms > *at_ms {
                    let Ok(beside) = spare.fit(candidate.profile, &candidate.minimum) else {
                        return blocked(vec![format!(
                            "starting now would delay {label}, queued ahead"
                        )]);
                    };
                    granted.cores = granted.cores.min(beside.cores);
                    granted.ram_mb = granted.ram_mb.min(beside.ram_mb);
                    spare.reserve(&granted);
                }
            }
            // A lowered lease holds its declared cores from its grant, so a later candidate in
            // the same pass does not take room its load will need.
            let extra = Extra {
                starting_cores: admission::hold_cores(candidate.declared_cores, &granted),
                ..Extra::default()
            };
            pass.rooms.reserve(&granted);
            if let Some(id) = candidate.id {
                pass.rooms.count(id, &extra);
            }
            pass.running.push(Running {
                extra,
                ..Running::starting(now_ms, &granted, candidate.profile)
            });
            if !low_impact {
                pass.draining += 1;
            }
            if !low_impact && !quick {
                pass.long += 1;
            }
            if is_benchmark {
                pass.exclusive = Some(candidate.label.clone());
            }
            return Decision {
                grant: Some(granted),
                reasons,
                progress: None,
                quiet,
            };
        }

        if matches!(pass.hold, Hold::Free) {
            pass.hold = if is_benchmark {
                Hold::Exclusive(candidate.label.clone())
            } else {
                // Pressure can fall at any moment, so a RAM-only head holds its room as if it had:
                // later jobs cannot keep starting past it and keep the pressure up.
                match admission::first_fit(
                    pass.rooms.may_swap,
                    &pass.running,
                    candidate.profile,
                    &candidate.minimum,
                    now_ms,
                ) {
                    Some((at_ms, mut spare)) => {
                        // The head starts as soon as its minimum fits, with what is free then.
                        if let Ok(granted) = spare.fit(candidate.profile, &candidate.minimum) {
                            spare.reserve(&granted);
                        }
                        Hold::Shadow {
                            label: candidate.label.clone(),
                            at_ms,
                            spare,
                        }
                    }
                    None => {
                        reasons.push(REASON_BEYOND_LEASES.to_owned());
                        Hold::Free
                    }
                }
            };
        }
        Decision {
            reasons,
            progress,
            ..Decision::default()
        }
    }

    /// Lower bound of the wait. A benchmark waits for the active leases to end, then for a
    /// full quiet window, then at most until the longest quiet wait runs out. Nobody knows when
    /// memory pressure falls, so a RAM-only job that waits only for that gets no estimate.
    fn wait_estimate(
        &self,
        profile: &JobProfile,
        minimum: &Minimum,
        kind: LeaseKind,
        requested_at_ms: i64,
        snapshot: &Snapshot,
        now_ms: i64,
    ) -> Option<u64> {
        let active = self.active();
        let running = admission::running(snapshot, &active);
        if kind == LeaseKind::BenchmarkExclusive {
            let quiet = &self.settings.quiet;
            let wait_ms = if running.is_empty() {
                match self.quiet.status(now_ms, requested_at_ms, quiet) {
                    Quiet::Measuring { left_ms, .. } | Quiet::Noisy { left_ms, .. } => left_ms,
                    Quiet::Quiet(_) | Quiet::Overdue(_) => 0,
                }
            } else {
                let drain_ms = running
                    .iter()
                    .map(|reservation| reservation.end_ms - now_ms)
                    .max()
                    .unwrap_or(0)
                    .max(0);
                drain_ms.saturating_add(quiet.window_ms)
            };
            return Some(admission::ms_to_secs_ceil(wait_ms)).filter(|&secs| secs > 0);
        }
        let room = Room::measure(snapshot, &active, self.settings.headroom_pct);
        admission::wait_estimate_secs(room, &running, profile, minimum, now_ms)
            .filter(|&secs| secs > 0)
    }
}

/// Whether `lease` needs no heartbeat: nobody sends one for an automatic lease, whose command
/// the daemon watches itself once it is granted.
fn lives_without_heartbeat(lease: &Lease) -> bool {
    lease.automatic.is_some() && lease.state == LeaseState::Active
}

/// Records that the command of `lease` is followed by its process tree, unless it is isolated
/// otherwise already. Windows leaves it unset, which the wire reads as the process tree, so its
/// output stays as it was before other OSes reported isolation.
fn follow_tree(lease: &mut Lease) {
    if cfg!(unix) && lease.isolation.is_none() {
        lease.isolation = Some(LeaseIsolation {
            kind: IsolationKind::Tree,
            scope: None,
            limits: EnforcedLimits::default(),
        });
    }
}

/// A verdict for a request that starts now.
fn fitting(reasons: Vec<String>) -> Verdict {
    Verdict {
        fits: true,
        reasons,
        wait_estimate_secs: None,
        benchmark: None,
    }
}

/// Why a drained machine still holds a benchmark back, or `None` when it may start.
fn quiet_wait(limits: &QuietLimits, status: Quiet) -> Option<(String, BenchmarkProgress)> {
    match status {
        Quiet::Measuring {
            measured_ms, load, ..
        } => {
            let measured_secs = u64::try_from(measured_ms / 1_000).unwrap_or(0);
            let needed_secs = admission::ms_to_secs_ceil(limits.window_ms);
            let reason = format!(
                "measuring background load: {measured_secs}s of {needed_secs}s so far \
                 (CPU {:.1}%, GPU {:.1}%)",
                load.cpu_pct, load.gpu_pct
            );
            let progress = BenchmarkProgress::Measuring {
                measured_secs,
                needed_secs,
                cpu_avg_pct: load.cpu_pct,
                gpu_avg_pct: load.gpu_pct,
            };
            Some((reason, progress))
        }
        Quiet::Noisy { load, left_ms } => {
            let grant_anyway_in_secs = admission::ms_to_secs_ceil(left_ms);
            let reason = format!(
                "background load is above the quiet limits (CPU {:.1}% of {:.0}%, GPU {:.1}% \
                 of {:.0}%); granted anyway in {grant_anyway_in_secs}s",
                load.cpu_pct, limits.cpu_pct, load.gpu_pct, limits.gpu_pct
            );
            let progress = BenchmarkProgress::Noisy {
                cpu_avg_pct: load.cpu_pct,
                gpu_avg_pct: load.gpu_pct,
                cpu_limit_pct: limits.cpu_pct,
                gpu_limit_pct: limits.gpu_pct,
                grant_anyway_in_secs,
            };
            Some((reason, progress))
        }
        Quiet::Quiet(_) | Quiet::Overdue(_) => None,
    }
}

/// The audit-trail reason of a benchmark grant.
fn grant_reason(limits: &QuietLimits, quiet: Option<Quiet>) -> String {
    let window_secs = admission::ms_to_secs_ceil(limits.window_ms);
    match quiet {
        Some(Quiet::Quiet(load)) => format!(
            "granted after {window_secs}s of quiet (CPU {:.1}%, GPU {:.1}%)",
            load.cpu_pct, load.gpu_pct
        ),
        Some(Quiet::Overdue(load)) => format!(
            "granted without quiet after {}s: CPU {:.1}%, GPU {:.1}% over the last \
             {window_secs}s",
            admission::ms_to_secs_ceil(limits.max_wait_ms),
            load.cpu_pct,
            load.gpu_pct
        ),
        _ => "granted".to_owned(),
    }
}

/// The least the queued `lease` may start with, from the minimums it recorded.
fn lease_minimum(lease: &Lease) -> Minimum {
    Minimum::of(
        lease.kind,
        &lease.profile,
        lease.min_cores,
        lease.min_ram_mb,
    )
}

/// `cores` rounded down to a tenth, as [`Room::fit`] rounds a shrunk grant, so a 3.9999
/// stays 4.0.
fn floor_to_tenth(cores: f64) -> f32 {
    (((cores + EPSILON) * 10.0).floor() / 10.0) as f32
}

/// The cores a lease on `from` grows to with `room` to grow into: `wanted`, or as much as fits
/// rounded down to a tenth, and `from` when that leaves nothing.
fn grown_cores(from: f32, wanted: f32, room: f64) -> f32 {
    let to = floor_to_tenth(f64::from(from) + room).min(wanted);
    if f64::from(to) > f64::from(from) + EPSILON {
        to
    } else {
        from
    }
}

/// [`grown_cores`] for RAM in MB, rounded down to [`RAM_STEP_MB`].
fn grown_ram(from: u64, wanted: u64, room: f64) -> u64 {
    // The cast drops the fraction; a room is never negative.
    let limit = from.saturating_add((room + EPSILON) as u64);
    if wanted <= limit {
        wanted
    } else {
        (limit / RAM_STEP_MB * RAM_STEP_MB).max(from)
    }
}

/// "granted 3.8 of 4.0 cores and 2.0 of 4.0 GB RAM" when `granted` shrank a request for
/// `asked`, naming only what shrank, or `None` when nothing did.
fn shrink_note(granted: &JobProfile, asked: &JobProfile) -> Option<String> {
    let cores = (granted.cores < asked.cores)
        .then(|| format!("{:.1} of {:.1} cores", granted.cores, asked.cores));
    let ram = (granted.ram_mb < asked.ram_mb).then(|| ram_share(granted.ram_mb, asked.ram_mb));
    let shrunk: Vec<String> = cores.into_iter().chain(ram).collect();
    (!shrunk.is_empty()).then(|| format!("granted {}", shrunk.join(" and ")))
}

/// "2.0 of 4.0 GB RAM", or in MB when both round to the same tenth of a GB.
fn ram_share(granted_mb: u64, asked_mb: u64) -> String {
    let gb = |mb: u64| format!("{:.1}", mb as f64 / 1_024.0);
    let (granted, asked) = (gb(granted_mb), gb(asked_mb));
    if granted == asked {
        format!("{granted_mb} of {asked_mb} MB RAM")
    } else {
        format!("{granted} of {asked} GB RAM")
    }
}

/// Whether a lease of `kind` and `profile` runs beside a benchmark.
fn is_low_impact(kind: LeaseKind, profile: &JobProfile) -> bool {
    kind == LeaseKind::Normal && profile.is_low_impact()
}

/// Whether a lease of `kind` and `profile` keeps a waiting benchmark draining for longer than
/// a quick job takes: a benchmark, or a normal lease that is neither low-impact nor quick.
fn is_long(kind: LeaseKind, profile: &JobProfile) -> bool {
    kind != LeaseKind::Normal || !(profile.is_low_impact() || profile.is_quick())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use allot_shared::types::{BoundProcess, LeaseBinding, PressureLevel};

    use super::*;
    use crate::test_support::{
        active_lease, holder, profile, queued_lease, session_usage, snapshot, unified_gpu,
    };

    const TTL_MS: i64 = 60_000;

    impl Ledger {
        fn room_with(&self, snapshot: &Snapshot, headroom_pct: f32) -> Room {
            self.rooms_with(snapshot, headroom_pct).may_swap
        }
    }

    fn settings() -> LedgerSettings {
        LedgerSettings {
            headroom_pct: 10.0,
            heartbeat_ttl_ms: TTL_MS,
            quiet: QuietLimits {
                cpu_pct: 10.0,
                gpu_pct: 10.0,
                window_ms: 10_000,
                max_wait_ms: 60_000,
            },
        }
    }

    /// Every holder is alive except the listed PIDs.
    struct Dead(HashSet<u32>);

    impl ProcessLiveness for Dead {
        fn is_alive(&self, holder: &Holder) -> bool {
            !self.0.contains(&holder.pid)
        }
    }

    fn alive() -> Dead {
        Dead(HashSet::new())
    }

    /// A reading taken at `taken_at_ms` that lists no process of the given PIDs.
    struct Reading {
        missing: HashSet<u32>,
        taken_at_ms: i64,
    }

    impl ProcessLiveness for Reading {
        fn is_alive(&self, holder: &Holder) -> bool {
            !self.missing.contains(&holder.pid)
        }

        fn covers(&self, at_ms: i64) -> bool {
            self.taken_at_ms >= at_ms
        }
    }

    fn idle() -> Snapshot {
        snapshot(0.0, 0, None)
    }

    fn busy() -> Snapshot {
        snapshot(50.0, 0, None)
    }

    /// A sample taken at `now_ms` with total CPU at `cpu_pct`; the quiet window and the
    /// benchmark meter count each sample once, by its timestamp.
    fn sample(now_ms: i64, cpu_pct: f32) -> Snapshot {
        Snapshot {
            taken_at_ms: now_ms,
            ..snapshot(cpu_pct, 0, None)
        }
    }

    /// Ticks once per second from `from_s` to `to_s` inclusive at `cpu_pct`, renewing every
    /// lease, and returns the leases granted.
    fn tick_seconds(ledger: &mut Ledger, from_s: i64, to_s: i64, cpu_pct: f32) -> Vec<i64> {
        let mut granted_ids = Vec::new();
        for second in from_s..=to_s {
            let now_ms = second * 1_000;
            renew_all(ledger, now_ms);
            granted_ids.extend(granted(&ledger.tick(
                now_ms,
                &sample(now_ms, cpu_pct),
                &alive(),
            )));
        }
        granted_ids
    }

    fn session(name: &str) -> SessionKey {
        holder(name).session
    }

    fn timed(cores: f32, est_secs: u64) -> JobProfile {
        JobProfile {
            est_secs,
            ..profile(cores, 1_000)
        }
    }

    fn enqueue(ledger: &mut Ledger, id: i64, cores: f32, est_secs: u64, now_ms: i64) {
        let lease = queued_lease(id, "s", timed(cores, est_secs), LeaseKind::Normal, now_ms);
        ledger.enqueue(lease).unwrap();
    }

    fn enqueue_benchmark(ledger: &mut Ledger, id: i64, now_ms: i64) {
        let lease = queued_lease(
            id,
            "bench",
            profile(1.0, 1_000),
            LeaseKind::BenchmarkExclusive,
            now_ms,
        );
        ledger.enqueue(lease).unwrap();
    }

    fn can_fit_benchmark(ledger: &Ledger, now_ms: i64) -> Verdict {
        let kind = LeaseKind::BenchmarkExclusive;
        ledger.can_fit(&profile(1.0, 1_000), None, None, kind, &idle(), now_ms)
    }

    fn granted(transitions: &[Transition]) -> Vec<i64> {
        transitions
            .iter()
            .filter(|transition| transition.to == LeaseState::Active)
            .map(|transition| transition.id.0)
            .collect()
    }

    fn states(ledger: &Ledger) -> Vec<(i64, LeaseState)> {
        ledger
            .leases()
            .iter()
            .map(|lease| (lease.id.0, lease.state))
            .collect()
    }

    fn has_reason(verdict: &Verdict, needle: &str) -> bool {
        verdict.reasons.iter().any(|reason| reason.contains(needle))
    }

    fn renew_all(ledger: &mut Ledger, now_ms: i64) {
        let ids: Vec<(LeaseId, SessionKey)> = ledger
            .leases()
            .iter()
            .map(|lease| (lease.id, lease.holder.session.clone()))
            .collect();
        for (id, session) in ids {
            ledger.heartbeat(id, &session, now_ms).unwrap();
        }
    }

    #[test]
    fn test_tick_grants_in_order_while_room_lasts() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        enqueue(&mut ledger, 2, 4.0, 300, 0);
        enqueue(&mut ledger, 3, 4.0, 300, 0);

        let transitions = ledger.tick(1_000, &idle(), &alive());
        assert_eq!(granted(&transitions), [1, 2]);
        assert_eq!(ledger.leases()[0].granted_at_ms, Some(1_000));
        assert_eq!(states(&ledger)[2], (3, LeaseState::Queued));
    }

    #[test]
    fn test_tick_background_load_blocks_until_it_drops() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        assert!(granted(&ledger.tick(1_000, &busy(), &alive())).is_empty());
        assert_eq!(granted(&ledger.tick(2_000, &idle(), &alive())), [1]);
    }

    #[test]
    fn test_tick_lowered_lease_holds_its_declared_cores_for_its_first_seconds() {
        let mut ledger = Ledger::new(settings());
        let lowered = Lease {
            declared_cores: Some(8.0),
            ..queued_lease(1, "s", timed(0.4, 600), LeaseKind::Normal, 0)
        };
        ledger.enqueue(lowered).unwrap();
        enqueue(&mut ledger, 2, 8.0, 300, 0);

        // Granted in the same pass, lease 1 already holds 8.0 of the 14.4 usable cores.
        assert_eq!(granted(&ledger.tick(0, &sample(0, 0.0), &alive())), [1]);
        assert!(granted(&ledger.tick(14_000, &sample(14_000, 0.0), &alive())).is_empty());
        let verdict = ledger
            .verdict_for(LeaseId(2), &sample(14_000, 0.0), 14_000)
            .unwrap();
        assert!(
            verdict
                .reasons
                .iter()
                .any(|reason| reason.contains("7.6 more held by lease 1 for its first 15 s")),
            "{verdict:?}"
        );
        assert_eq!(
            granted(&ledger.tick(15_000, &sample(15_000, 0.0), &alive())),
            [2]
        );
    }

    #[test]
    fn test_release_frees_room_for_the_queued_lease() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        enqueue(&mut ledger, 2, 8.0, 300, 0);
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [1]);

        let released = ledger.release(LeaseId(1), &session("s"), 5_000).unwrap();
        assert_eq!(released.lease.state, LeaseState::Released);
        assert_eq!(released.lease.ended_at_ms, Some(5_000));
        assert_eq!(released.run, None);
        assert_eq!(granted(&ledger.tick(6_000, &idle(), &alive())), [2]);
        assert_eq!(states(&ledger), [(2, LeaseState::Active)]);
    }

    #[test]
    fn test_short_request_backfills_ahead_of_a_blocked_head() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        // The head fits once lease 1 ends at 300 s; a 60 s job ends before then.
        enqueue(&mut ledger, 2, 10.0, 300, 0);
        enqueue(&mut ledger, 3, 4.0, 60, 0);
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [3]);
    }

    #[test]
    fn test_long_request_backfills_only_into_room_the_head_leaves() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        // At 300 s the head takes 10 of 14.4 cores, leaving 4.4 for jobs still running then.
        enqueue(&mut ledger, 2, 10.0, 300, 0);
        enqueue(&mut ledger, 3, 2.0, 600, 0);
        enqueue(&mut ledger, 4, 2.0, 600, 0);
        enqueue(&mut ledger, 5, 2.0, 600, 0);
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [3, 4]);

        let verdict = ledger.can_fit(
            &timed(2.0, 600),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            1_000,
        );
        assert!(!verdict.fits);
        assert!(has_reason(&verdict, "delay lease 2"), "{verdict:?}");
    }

    #[test]
    fn test_large_request_is_not_starved_by_a_stream_of_small_ones() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        enqueue(&mut ledger, 2, 12.0, 300, 0);

        // A long two-core job arrives every 10 s while lease 1 runs.
        for (offset, second) in (10..300).step_by(10).enumerate() {
            let now_ms = second * 1_000;
            enqueue(&mut ledger, 10 + offset as i64, 2.0, 600, now_ms);
            renew_all(&mut ledger, now_ms);
            ledger.tick(now_ms, &idle(), &alive());
        }

        ledger.release(LeaseId(1), &session("s"), 300_000).unwrap();
        renew_all(&mut ledger, 300_000);
        let transitions = ledger.tick(300_000, &idle(), &alive());
        assert_eq!(granted(&transitions).first(), Some(&2));
    }

    #[test]
    fn test_benchmark_waits_for_a_full_quiet_window() {
        let mut ledger = Ledger::new(settings());
        enqueue_benchmark(&mut ledger, 1, 0);
        assert!(tick_seconds(&mut ledger, 0, 0, 50.0).is_empty());
        assert!(tick_seconds(&mut ledger, 1, 6, 0.0).is_empty());

        let waiting = ledger.verdict_for(LeaseId(1), &idle(), 6_000).unwrap();
        assert_eq!(waiting.wait_estimate_secs, Some(4));
        assert!(
            has_reason(&waiting, "measuring background load: 6s of 10s"),
            "{waiting:?}"
        );
        let Some(BenchmarkProgress::Measuring {
            measured_secs: 6,
            needed_secs: 10,
            cpu_avg_pct,
            ..
        }) = waiting.benchmark
        else {
            panic!("{waiting:?}");
        };
        assert!((cpu_avg_pct - 50.0 / 7.0).abs() < 1e-3, "{cpu_avg_pct}");

        assert!(tick_seconds(&mut ledger, 7, 9, 0.0).is_empty());
        renew_all(&mut ledger, 10_000);
        let transitions = ledger.tick(10_000, &sample(10_000, 0.0), &alive());
        assert_eq!(granted(&transitions), [1]);
        assert_eq!(
            transitions[0].reason,
            "granted after 10s of quiet (CPU 0.0%, GPU 0.0%)"
        );
    }

    #[test]
    fn test_benchmark_one_second_spike_does_not_restart_the_quiet_window() {
        let mut ledger = Ledger::new(settings());
        enqueue_benchmark(&mut ledger, 1, 0);
        assert!(tick_seconds(&mut ledger, 0, 4, 3.0).is_empty());
        assert!(tick_seconds(&mut ledger, 5, 5, 50.0).is_empty());
        // The window (1 to 10 s) averages 7.7%, under the 10% limit.
        assert_eq!(tick_seconds(&mut ledger, 6, 10, 3.0), [1]);
    }

    #[test]
    fn test_benchmark_on_a_noisy_machine_is_granted_without_quiet_after_the_longest_wait() {
        let mut ledger = Ledger::new(settings());
        enqueue_benchmark(&mut ledger, 1, 0);
        assert!(tick_seconds(&mut ledger, 0, 30, 15.0).is_empty());

        let noisy = ledger.verdict_for(LeaseId(1), &idle(), 30_000).unwrap();
        assert_eq!(noisy.wait_estimate_secs, Some(30));
        assert!(
            matches!(
                noisy.benchmark,
                Some(BenchmarkProgress::Noisy {
                    grant_anyway_in_secs: 30,
                    ..
                })
            ),
            "{noisy:?}"
        );
        assert!(has_reason(&noisy, "above the quiet limits"), "{noisy:?}");

        assert!(tick_seconds(&mut ledger, 31, 59, 15.0).is_empty());
        renew_all(&mut ledger, 60_000);
        let transitions = ledger.tick(60_000, &sample(60_000, 15.0), &alive());
        assert_eq!(granted(&transitions), [1]);
        assert!(
            transitions[0]
                .reason
                .starts_with("granted without quiet after 60s: CPU 15.0%"),
            "{transitions:?}"
        );

        assert_eq!(ledger.quiet_at_start(LeaseId(1)), Some(false));
        tick_seconds(&mut ledger, 61, 62, 15.0);
        let released = ledger
            .release(LeaseId(1), &session("bench"), 63_000)
            .unwrap();
        assert!(!released.run.unwrap().noise.quiet_at_start);
    }

    #[test]
    fn test_benchmark_release_reports_noise_and_holder_usage() {
        let mut ledger = Ledger::new(settings());
        enqueue_benchmark(&mut ledger, 1, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 10, 0.0), [1]);
        assert_eq!(ledger.quiet_at_start(LeaseId(1)), Some(true));
        for second in 11..=12 {
            let mut busy_sample = sample(second * 1_000, 60.0);
            busy_sample.sessions = vec![session_usage("bench", 8.0), session_usage("other", 0.32)];
            ledger.tick(second * 1_000, &busy_sample, &alive());
        }

        let released = ledger
            .release(LeaseId(1), &session("bench"), 13_000)
            .unwrap();
        let run = released.run.unwrap();
        // 0.32 of 16 cores is 2%; the holder's own 8 cores are not noise.
        assert!((run.noise.avg_cpu_pct - 2.0).abs() < 1e-4, "{run:?}");
        assert!(run.noise.quiet_at_start);
        assert_eq!(run.holder_peak.cores, 8.0);
        assert_eq!(run.holder_avg.cores, 8.0);
    }

    #[test]
    fn test_normal_release_reports_holder_usage() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        // Only benchmark leases say whether they started quiet.
        assert_eq!(ledger.quiet_at_start(LeaseId(1)), None);
        for (second, cores) in [(1, 4.0), (2, 12.0)] {
            let mut busy_sample = sample(second * 1_000, 50.0);
            busy_sample.sessions = vec![session_usage("s", cores)];
            ledger.tick(second * 1_000, &busy_sample, &alive());
        }

        let run = ledger
            .release(LeaseId(1), &session("s"), 3_000)
            .unwrap()
            .run
            .unwrap();
        assert_eq!(run.holder_peak.cores, 12.0);
        assert_eq!(run.holder_avg.cores, 8.0);
        assert!(!run.overlapped);
    }

    #[test]
    fn test_end_kills_another_sessions_active_lease_and_keeps_its_run() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        let mut busy_sample = sample(1_000, 50.0);
        busy_sample.sessions = vec![session_usage("s", 6.0)];
        ledger.tick(1_000, &busy_sample, &alive());

        let ended = ledger.end(LeaseId(1), EndCause::Killed, 2_000).unwrap();
        assert_eq!(ended.lease.state, LeaseState::Expired);
        assert_eq!(ended.lease.end_cause, Some(EndCause::Killed));
        assert_eq!(ended.lease.ended_at_ms, Some(2_000));
        assert_eq!(ended.run.unwrap().holder_peak.cores, 6.0);
        assert!(ledger.leases().is_empty());
    }

    #[test]
    fn test_end_removes_a_queued_lease_without_a_run() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);

        let ended = ledger.end(LeaseId(1), EndCause::Removed, 500).unwrap();
        assert_eq!(ended.lease.state, LeaseState::Expired);
        assert_eq!(ended.lease.end_cause, Some(EndCause::Removed));
        assert_eq!(ended.run, None);
        assert_eq!(
            ledger.end(LeaseId(1), EndCause::Removed, 600).unwrap_err(),
            LedgerError::NotFound(LeaseId(1))
        );
    }

    #[test]
    fn test_bind_adds_each_tool_call_to_an_owned_active_lease_only() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        let binding = |tool_use_id: &str, bound_at_ms| LeaseBinding {
            tool_use_id: tool_use_id.into(),
            bound_at_ms,
            root: None,
            guard: false,
            ended: false,
        };
        assert_eq!(
            ledger
                .bind(LeaseId(1), &session("s"), binding("first", 1_000))
                .unwrap_err(),
            LedgerError::NotActive(LeaseId(1))
        );
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);

        ledger
            .bind(LeaseId(1), &session("s"), binding("first", 1_000))
            .unwrap();
        ledger
            .bind(LeaseId(1), &session("s"), binding("second", 2_000))
            .unwrap();
        let bound = ledger
            .bind(LeaseId(1), &session("s"), binding("first", 3_000))
            .unwrap();
        assert_eq!(
            bound.bindings,
            [binding("first", 3_000), binding("second", 2_000)]
        );
        let kind = bound.isolation.as_ref().map(|isolation| isolation.kind);
        assert_eq!(kind, cfg!(unix).then_some(IsolationKind::Tree));
        assert_eq!(
            bound
                .isolation
                .as_ref()
                .and_then(|isolation| isolation.scope.as_ref()),
            None
        );
        assert_eq!(
            ledger
                .bind(LeaseId(1), &session("other"), binding("third", 4_000))
                .unwrap_err(),
            LedgerError::NotOwner(LeaseId(1))
        );
        assert_eq!(
            ledger
                .bind(LeaseId(9), &session("s"), binding("third", 4_000))
                .unwrap_err(),
            LedgerError::NotFound(LeaseId(9))
        );
    }

    #[test]
    fn test_set_isolation_survives_a_later_binding() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        let cgroup = LeaseIsolation {
            kind: IsolationKind::Cgroup,
            scope: Some("allot-1-0a1b2c3d.scope".into()),
            limits: EnforcedLimits {
                cpu_cores: Some(8.0),
                ..EnforcedLimits::default()
            },
        };
        assert_eq!(
            ledger
                .set_isolation(LeaseId(1), cgroup.clone())
                .unwrap_err(),
            LedgerError::NotActive(LeaseId(1))
        );
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        ledger.set_isolation(LeaseId(1), cgroup.clone()).unwrap();
        let binding = LeaseBinding {
            tool_use_id: "toolu_02".into(),
            bound_at_ms: 2_000,
            root: None,
            guard: false,
            ended: false,
        };
        let bound = ledger.bind(LeaseId(1), &session("s"), binding).unwrap();
        assert_eq!(bound.isolation, Some(cgroup.clone()));
        assert_eq!(
            ledger.set_isolation(LeaseId(9), cgroup).unwrap_err(),
            LedgerError::NotFound(LeaseId(9))
        );
    }

    #[test]
    fn test_end_call_marks_the_calls_report_on_its_sessions_leases() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        for tool_use_id in ["toolu_01", "toolu_02"] {
            let binding = LeaseBinding {
                tool_use_id: tool_use_id.into(),
                bound_at_ms: 2_000,
                root: None,
                guard: false,
                ended: false,
            };
            ledger.bind(LeaseId(1), &session("s"), binding).unwrap();
        }
        ledger.end_call(&session("other"), "toolu_01");
        ledger.end_call(&session("s"), "toolu_02");
        let ended: Vec<bool> = ledger.leases()[0]
            .bindings
            .iter()
            .map(|binding| binding.ended)
            .collect();
        assert_eq!(ended, [false, true]);
    }

    #[test]
    fn test_observed_scope_usage_reaches_the_run() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        let usage = ScopeUsage {
            cores: 6.5,
            ram_mb: 2_048,
        };
        ledger.observe_scopes(&[(LeaseId(1), usage), (LeaseId(9), usage)]);
        let mut busy = sample(1_000, 60.0);
        busy.sessions = vec![session_usage("s", 7.0)];
        ledger.tick(1_000, &busy, &alive());
        let run = ledger
            .release(LeaseId(1), &session("s"), 2_000)
            .unwrap()
            .run
            .unwrap();
        assert_eq!(run.holder_peak.cores, 6.5);
        assert_eq!(run.holder_peak.ram_mb, 2_048);
    }

    #[test]
    fn test_second_active_lease_of_a_session_marks_both_runs_overlapped() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 2.0, 300, 0);
        let other = queued_lease(2, "other", timed(2.0, 300), LeaseKind::Normal, 0);
        ledger.enqueue(other).unwrap();
        assert_eq!(tick_seconds(&mut ledger, 0, 1, 0.0), [1, 2]);
        enqueue(&mut ledger, 3, 2.0, 300, 2_000);
        assert_eq!(tick_seconds(&mut ledger, 2, 3, 0.0), [3]);

        // Lease 3 ended before lease 1, but lease 1 still shared the session with it.
        let third = ledger.release(LeaseId(3), &session("s"), 4_000).unwrap();
        tick_seconds(&mut ledger, 4, 5, 0.0);
        let first = ledger.release(LeaseId(1), &session("s"), 6_000).unwrap();
        let alone = ledger
            .release(LeaseId(2), &session("other"), 6_000)
            .unwrap();
        assert!(third.run.unwrap().overlapped);
        assert!(first.run.unwrap().overlapped);
        assert!(!alone.run.unwrap().overlapped);
    }

    #[test]
    fn test_expired_lease_drops_its_meter() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 2.0, 300, 0);
        assert_eq!(tick_seconds(&mut ledger, 0, 1, 0.0), [1]);
        let dead = Dead(HashSet::from([holder("s").pid]));
        ledger.tick(2_000, &sample(2_000, 0.0), &dead);
        assert!(ledger.meters.is_empty());
    }

    #[test]
    fn test_ceiling_is_the_room_with_every_active_lease_ended() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        // 16 cores less 10% headroom; lease 1's reservation does not count.
        let ceiling = ledger.ceiling(&idle());
        assert!((ceiling.cores - 14.4).abs() < 1e-6, "{ceiling:?}");
        let busy_ceiling = ledger.ceiling(&busy());
        assert!((busy_ceiling.cores - 6.4).abs() < 1e-6, "{busy_ceiling:?}");
    }

    #[test]
    fn test_benchmark_drains_the_machine_and_then_runs_alone() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 4.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        enqueue_benchmark(&mut ledger, 2, 0);
        enqueue(&mut ledger, 3, 1.0, 30, 0);

        assert!(granted(&ledger.tick(20_000, &idle(), &alive())).is_empty());
        let waiting = ledger.can_fit(
            &profile(1.0, 1_000),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            20_000,
        );
        assert!(
            has_reason(&waiting, "waiting for the machine to drain"),
            "{waiting:?}"
        );
        let draining = ledger.verdict_for(LeaseId(2), &idle(), 20_000).unwrap();
        assert_eq!(
            draining.benchmark,
            Some(BenchmarkProgress::Draining { active_leases: 1 })
        );

        ledger.release(LeaseId(1), &session("s"), 30_000).unwrap();
        // The quiet window starts at the drain, not at the earlier idle ticks.
        assert!(tick_seconds(&mut ledger, 30, 39, 1.0).is_empty());
        assert_eq!(tick_seconds(&mut ledger, 40, 40, 1.0), [2]);

        let held = ledger.can_fit(
            &profile(1.0, 1_000),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            41_000,
        );
        assert!(!held.fits);
        assert!(
            has_reason(&held, "benchmark lease 2 holds the machine"),
            "{held:?}"
        );
        assert_eq!(states(&ledger)[1], (3, LeaseState::Queued));
    }

    fn enqueue_low_impact(ledger: &mut Ledger, id: i64, now_ms: i64) {
        let tiny = JobProfile {
            est_secs: 60,
            ..profile(0.25, 200)
        };
        let lease = queued_lease(id, "tiny", tiny, LeaseKind::Normal, now_ms);
        ledger.enqueue(lease).unwrap();
    }

    #[test]
    fn test_quick_lease_starts_while_a_benchmark_drains_a_long_one() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 4.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        enqueue_benchmark(&mut ledger, 2, 0);
        enqueue(&mut ledger, 3, 2.0, 10, 0);
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [3]);
        let draining = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert_eq!(
            draining.benchmark,
            Some(BenchmarkProgress::Draining { active_leases: 2 })
        );

        // Once only quick leases keep the benchmark waiting, no further quick one starts.
        ledger.release(LeaseId(1), &session("s"), 2_000).unwrap();
        enqueue(&mut ledger, 4, 2.0, 10, 2_000);
        assert!(granted(&ledger.tick(3_000, &idle(), &alive())).is_empty());
        let held = ledger.verdict_for(LeaseId(4), &idle(), 3_000).unwrap();
        assert!(
            has_reason(&held, "waiting for the machine to drain"),
            "{held:?}"
        );
    }

    #[test]
    fn test_quick_lease_waits_while_a_benchmark_measures_or_runs() {
        let mut ledger = Ledger::new(settings());
        enqueue_benchmark(&mut ledger, 1, 0);
        enqueue(&mut ledger, 2, 2.0, 10, 0);
        // Measuring quiet: nothing else is active, so the quick lease would disturb it.
        assert!(tick_seconds(&mut ledger, 0, 5, 1.0).is_empty());
        assert_eq!(tick_seconds(&mut ledger, 6, 12, 1.0), [1]);
        let held = ledger.verdict_for(LeaseId(2), &idle(), 13_000).unwrap();
        assert!(has_reason(&held, "holds the machine"), "{held:?}");
    }

    #[test]
    fn test_low_impact_lease_runs_beside_a_benchmark_and_never_holds_its_drain() {
        let mut ledger = Ledger::new(settings());
        enqueue_low_impact(&mut ledger, 1, 0);
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1]);
        enqueue_benchmark(&mut ledger, 2, 0);
        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 0).unwrap();
        assert!(
            !matches!(verdict.benchmark, Some(BenchmarkProgress::Draining { .. })),
            "{verdict:?}"
        );
        // The quiet window runs with the low-impact lease still active.
        assert_eq!(tick_seconds(&mut ledger, 1, 12, 1.0), [2]);

        enqueue_low_impact(&mut ledger, 3, 13_000);
        enqueue(&mut ledger, 4, 1.0, 300, 13_000);
        assert_eq!(tick_seconds(&mut ledger, 13, 13, 1.0), [3]);
        assert_eq!(states(&ledger)[3], (4, LeaseState::Queued));
    }

    #[test]
    fn test_benchmark_wait_estimate_is_drain_plus_quiet() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 4.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        let verdict = can_fit_benchmark(&ledger, 100_000);
        assert!(!verdict.fits);
        assert_eq!(verdict.wait_estimate_secs, Some(210));
    }

    #[test]
    fn test_can_fit_reports_shortfall_queue_and_wait() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        enqueue(&mut ledger, 2, 12.0, 300, 0);

        let verdict = ledger.can_fit(
            &profile(8.0, 1_000),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            100_000,
        );
        assert!(!verdict.fits);
        assert!(has_reason(&verdict, "cores:"), "{verdict:?}");
        assert!(
            has_reason(&verdict, "1 lease(s) queued ahead"),
            "{verdict:?}"
        );
        assert_eq!(verdict.wait_estimate_secs, Some(200));

        let small = ledger.can_fit(
            &timed(1.0, 30),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            100_000,
        );
        assert_eq!((small.fits, small.wait_estimate_secs), (true, None));
    }

    #[test]
    fn test_can_fit_never_fitting_request_has_no_estimate() {
        let ledger = Ledger::new(settings());
        let verdict = ledger.can_fit(
            &profile(64.0, 1_000),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            0,
        );
        assert!(!verdict.fits);
        assert!(has_reason(&verdict, REASON_BEYOND_LEASES), "{verdict:?}");
        assert_eq!(verdict.wait_estimate_secs, None);
    }

    #[test]
    fn test_can_fit_with_reclaimable_memory_fits_beside_a_large_wired_model() {
        let ledger = Ledger::new(settings());
        let mut machine = idle();
        // A Mac at normal pressure with a model wired: only 12000 of the 31000 MB used is held.
        machine.memory.used_mb = 31_000;
        machine.memory.reclaimable_mb = 19_000;
        let verdict = ledger.can_fit(
            &profile(4.0, 4_096),
            None,
            None,
            LeaseKind::Normal,
            &machine,
            0,
        );
        assert!(verdict.fits, "{verdict:?}");

        // Under pressure the same machine reclaims nothing, and no lease can make room.
        machine.memory.reclaimable_mb = 0;
        let verdict = ledger.can_fit(
            &profile(4.0, 4_096),
            None,
            None,
            LeaseKind::Normal,
            &machine,
            0,
        );
        assert!(!verdict.fits);
        assert!(has_reason(&verdict, REASON_BEYOND_LEASES), "{verdict:?}");
        assert_eq!(verdict.wait_estimate_secs, None);
    }

    #[test]
    fn test_missing_heartbeat_expires_queued_and_active_leases() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        enqueue(&mut ledger, 2, 12.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        assert!(ledger.tick(TTL_MS - 1, &idle(), &alive()).is_empty());

        let transitions = ledger.tick(TTL_MS, &idle(), &alive());
        let expired = [1, 2].map(|id| Transition {
            id: LeaseId(id),
            to: LeaseState::Expired,
            reason: "no heartbeat for 60s".into(),
            shrunk_to: None,
            call: None,
        });
        assert_eq!(transitions, expired);
        assert!(ledger.leases().is_empty());
    }

    #[test]
    fn test_heartbeat_extends_the_deadline() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        let lease = ledger.heartbeat(LeaseId(1), &session("s"), 30_000).unwrap();
        assert_eq!(lease.expires_at_ms, 30_000 + TTL_MS);
        assert_eq!(granted(&ledger.tick(TTL_MS, &idle(), &alive())), [1]);
        let transitions = ledger.tick(30_000 + TTL_MS, &idle(), &alive());
        assert_eq!(transitions[0].to, LeaseState::Expired);
    }

    #[test]
    fn test_dead_holder_is_reaped_and_frees_room() {
        let mut ledger = Ledger::new(settings());
        let doomed = queued_lease(1, "doomed", profile(8.0, 1_000), LeaseKind::Normal, 0);
        let waiting = queued_lease(2, "alive", profile(8.0, 1_000), LeaseKind::Normal, 0);
        ledger.enqueue(doomed).unwrap();
        ledger.enqueue(waiting).unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1]);

        let dead = Dead(HashSet::from([holder("doomed").pid]));
        let transitions = ledger.tick(1_000, &idle(), &dead);
        let reaped = Transition {
            id: LeaseId(1),
            to: LeaseState::Expired,
            reason: "holder process exited".into(),
            shrunk_to: None,
            call: None,
        };
        assert_eq!(transitions[0], reaped);
        assert_eq!(granted(&transitions), [2]);
    }

    #[test]
    fn test_holder_a_reading_from_before_its_request_lacks_is_not_reaped() {
        let mut ledger = Ledger::new(settings());
        let lease = queued_lease(1, "fresh", profile(1.0, 100), LeaseKind::Normal, 5_000);
        let fresh = holder("fresh").pid;
        ledger.enqueue(lease).unwrap();

        // The reading was taken before the holder asked, so it only predates the holder.
        let before = Reading {
            missing: HashSet::from([fresh]),
            taken_at_ms: 4_000,
        };
        let transitions = ledger.tick(5_100, &idle(), &before);
        assert_eq!(granted(&transitions), [1]);
        assert!(
            transitions
                .iter()
                .all(|transition| transition.to != LeaseState::Expired),
            "{transitions:?}"
        );

        // Once a reading taken after the request still lacks it, the holder has exited.
        let after = Reading {
            missing: HashSet::from([fresh]),
            taken_at_ms: 6_000,
        };
        let transitions = ledger.tick(6_100, &idle(), &after);
        assert_eq!(transitions[0].to, LeaseState::Expired);
        assert_eq!(transitions[0].reason, "holder process exited");
    }

    #[test]
    fn test_ledger_refuses_bad_requests() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 1.0, 300, 0);

        let duplicate = queued_lease(1, "s", profile(1.0, 1), LeaseKind::Normal, 0);
        let error = ledger.enqueue(duplicate);
        assert_eq!(error, Err(LedgerError::AlreadyTracked(LeaseId(1))));
        let mut active = queued_lease(2, "s", profile(1.0, 1), LeaseKind::Normal, 0);
        active.state = LeaseState::Active;
        assert_eq!(
            ledger.enqueue(active),
            Err(LedgerError::NotQueued(LeaseId(2)))
        );

        let error = ledger.release(LeaseId(1), &session("other"), 0);
        assert_eq!(error, Err(LedgerError::NotOwner(LeaseId(1))));
        let error = ledger
            .heartbeat(LeaseId(9), &session("s"), 0)
            .map(|lease| lease.id);
        assert_eq!(error, Err(LedgerError::NotFound(LeaseId(9))));
        assert_eq!(
            LedgerError::NotOwner(LeaseId(1)).to_string(),
            "lease 1 belongs to another session"
        );
    }

    #[test]
    fn test_verdict_for_explains_each_tracked_lease() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        enqueue(&mut ledger, 2, 12.0, 300, 0);
        enqueue(&mut ledger, 3, 12.0, 300, 0);

        let running = ledger.verdict_for(LeaseId(1), &idle(), 1_000).unwrap();
        assert!(running.fits && running.reasons.is_empty());
        let head = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert!(!head.fits);
        assert!(has_reason(&head, "cores:"), "{head:?}");
        assert_eq!(head.wait_estimate_secs, Some(299));
        let second = ledger.verdict_for(LeaseId(3), &idle(), 1_000).unwrap();
        assert!(has_reason(&second, "1 lease(s) queued ahead"), "{second:?}");
        assert_eq!(ledger.verdict_for(LeaseId(9), &idle(), 1_000), None);
    }

    #[test]
    fn test_restore_keeps_state_and_order_and_gives_a_fresh_deadline() {
        let mut ledger = Ledger::new(settings());
        let mut active = queued_lease(1, "s", timed(8.0, 300), LeaseKind::Normal, 0);
        active.state = LeaseState::Active;
        active.granted_at_ms = Some(1_000);
        active.expires_at_ms = 5_000;
        let mut late = queued_lease(2, "s", timed(12.0, 300), LeaseKind::Normal, 0);
        late.expires_at_ms = 500_000;

        let restored = ledger.restore(active, 200_000).unwrap();
        assert_eq!(restored.expires_at_ms, 200_000 + TTL_MS);
        let restored = ledger.restore(late, 200_000).unwrap();
        assert_eq!(restored.expires_at_ms, 500_000);
        assert_eq!(
            states(&ledger),
            [(1, LeaseState::Active), (2, LeaseState::Queued)]
        );
        // The restored active lease still holds its cores, so lease 2 waits for it.
        assert!(granted(&ledger.tick(201_000, &idle(), &alive())).is_empty());
    }

    #[test]
    fn test_restore_keeps_the_lease_bindings() {
        let mut ledger = Ledger::new(settings());
        let mut active = queued_lease(1, "s", timed(2.0, 300), LeaseKind::Normal, 0);
        active.state = LeaseState::Active;
        active.bindings = vec![LeaseBinding {
            tool_use_id: "toolu_01AbC".into(),
            bound_at_ms: 900,
            root: Some(BoundProcess {
                pid: 30_112,
                start_time: 1,
            }),
            guard: false,
            ended: false,
        }];
        let bindings = active.bindings.clone();
        assert_eq!(ledger.restore(active, 10_000).unwrap().bindings, bindings);
        assert_eq!(ledger.leases()[0].bindings, bindings);
    }

    #[test]
    fn test_set_bindings_replaces_the_list_of_an_active_lease_only() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        let found = vec![LeaseBinding {
            tool_use_id: "toolu_01AbC".into(),
            bound_at_ms: 900,
            root: None,
            guard: false,
            ended: false,
        }];
        assert_eq!(
            ledger.set_bindings(LeaseId(1), found.clone()).unwrap_err(),
            LedgerError::NotActive(LeaseId(1))
        );
        assert_eq!(tick_seconds(&mut ledger, 0, 0, 0.0), [1]);
        let set = ledger.set_bindings(LeaseId(1), found.clone()).unwrap();
        assert_eq!(set.bindings, found);
        assert!(
            ledger
                .set_bindings(LeaseId(1), Vec::new())
                .unwrap()
                .bindings
                .is_empty()
        );
        assert_eq!(
            ledger.set_bindings(LeaseId(9), found).unwrap_err(),
            LedgerError::NotFound(LeaseId(9))
        );
    }

    #[test]
    fn test_restored_active_lease_is_released_without_a_run() {
        let mut ledger = Ledger::new(settings());
        let mut active = queued_lease(1, "s", timed(2.0, 300), LeaseKind::Normal, 0);
        active.state = LeaseState::Active;
        active.granted_at_ms = Some(0);
        ledger.restore(active, 10_000).unwrap();
        tick_seconds(&mut ledger, 11, 12, 0.0);

        let released = ledger.release(LeaseId(1), &session("s"), 13_000).unwrap();
        assert_eq!(released.lease.state, LeaseState::Released);
        assert_eq!(released.run, None);
    }

    #[test]
    fn test_restored_lease_of_a_dead_holder_is_reaped_on_the_first_tick() {
        let mut ledger = Ledger::new(settings());
        let mut active = queued_lease(1, "gone", timed(2.0, 300), LeaseKind::Normal, 0);
        active.state = LeaseState::Active;
        ledger.restore(active, 10_000).unwrap();

        let dead = Dead(HashSet::from([holder("gone").pid]));
        let transitions = ledger.tick(11_000, &idle(), &dead);
        assert_eq!(transitions[0].reason, "holder process exited");
        assert!(ledger.leases().is_empty());
    }

    #[test]
    fn test_restore_refuses_ended_and_tracked_leases() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 1.0, 300, 0);
        let duplicate = queued_lease(1, "s", profile(1.0, 1), LeaseKind::Normal, 0);
        assert_eq!(
            ledger.restore(duplicate, 0).map(|lease| lease.id),
            Err(LedgerError::AlreadyTracked(LeaseId(1)))
        );
        let mut ended = queued_lease(2, "s", profile(1.0, 1), LeaseKind::Normal, 0);
        ended.state = LeaseState::Expired;
        assert_eq!(
            ledger.restore(ended, 0).map(|lease| lease.id),
            Err(LedgerError::Ended(LeaseId(2)))
        );
    }

    #[test]
    fn test_settings_from_config_converts_seconds() {
        let settings = LedgerSettings::from_config(&Config::default());
        assert_eq!(settings.heartbeat_ttl_ms, 60_000);
        assert_eq!(settings.quiet.window_ms, 10_000);
        assert_eq!(settings.quiet.max_wait_ms, 60_000);
        assert_eq!(settings.headroom_pct, 15.0);
    }

    /// A normal lease asking for `profile` that may start with as few as `min_cores`.
    fn shrinkable(id: i64, profile: JobProfile, min_cores: f32, now_ms: i64) -> Lease {
        Lease {
            asked_cores: Some(profile.cores),
            min_cores: Some(min_cores),
            ..queued_lease(id, "s", profile, LeaseKind::Normal, now_ms)
        }
    }

    fn approx(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 1e-4
    }

    fn cores_of(ledger: &Ledger, id: i64) -> f32 {
        let lease = ledger
            .leases()
            .iter()
            .find(|lease| lease.id.0 == id)
            .unwrap();
        lease.profile.cores
    }

    #[test]
    fn test_head_shrinks_to_the_free_cores() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        // 14.4 usable cores minus the 8.0 lease 1 holds.
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 4.0, 0))
            .unwrap();

        let transitions = ledger.tick(1_000, &idle(), &alive());
        assert_eq!(granted(&transitions), [2]);
        assert_eq!(transitions[0].reason, "granted 6.4 of 8.0 cores");
        assert!(approx(transitions[0].shrunk_to.unwrap().cores, 6.4));
        assert!(approx(cores_of(&ledger, 2), 6.4));
        let lease = &ledger.leases()[1];
        assert_eq!(lease.asked_cores, Some(8.0));
        assert_eq!(lease.asked_profile().cores, 8.0);

        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert!(verdict.fits);
        assert_eq!(verdict.reasons, ["granted 6.4 of 8.0 cores"]);
    }

    #[test]
    fn test_full_grant_is_not_marked_as_shrunk() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable(1, timed(8.0, 300), 4.0, 0))
            .unwrap();
        let transitions = ledger.tick(0, &idle(), &alive());
        assert_eq!(transitions[0].reason, "granted");
        assert_eq!(transitions[0].shrunk_to, None);
        assert_eq!(cores_of(&ledger, 1), 8.0);
    }

    #[test]
    fn test_request_below_its_minimum_waits() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 12.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 4.0, 0))
            .unwrap();

        assert!(granted(&ledger.tick(1_000, &idle(), &alive())).is_empty());
        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert!(!verdict.fits);
        assert!(
            has_reason(&verdict, "cores: 8.0 requested (at least 4.0), 2.4 free"),
            "{verdict:?}"
        );
        assert_eq!(verdict.wait_estimate_secs, Some(299));
    }

    #[test]
    fn test_lease_without_a_minimum_never_shrinks() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        enqueue(&mut ledger, 2, 8.0, 300, 0);
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1]);
        assert_eq!(states(&ledger)[1], (2, LeaseState::Queued));
    }

    #[test]
    fn test_benchmark_never_shrinks() {
        let ledger = Ledger::new(settings());
        // Half the machine is busy outside leases: 6.4 of 14.4 cores are free.
        let kind = LeaseKind::BenchmarkExclusive;
        let verdict = ledger.can_fit(&profile(8.0, 1_000), Some(4.0), None, kind, &busy(), 0);
        assert!(!verdict.fits);
        assert!(
            has_reason(&verdict, "cores: 8.0 requested, 6.4 free"),
            "{verdict:?}"
        );

        let mut ledger = Ledger::new(settings());
        let mut bench = shrinkable(1, profile(8.0, 1_000), 4.0, 0);
        bench.kind = kind;
        ledger.enqueue(bench).unwrap();
        let verdict = ledger.verdict_for(LeaseId(1), &busy(), 0).unwrap();
        assert!(
            has_reason(&verdict, "cores: 8.0 requested, 6.4 free"),
            "{verdict:?}"
        );
    }

    #[test]
    fn test_release_of_a_shrunk_lease_frees_what_it_held() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 4.0, 0))
            .unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1, 2]);
        enqueue(&mut ledger, 3, 6.4, 300, 0);
        assert!(granted(&ledger.tick(1_000, &idle(), &alive())).is_empty());

        let released = ledger.release(LeaseId(2), &session("s"), 2_000).unwrap();
        assert!(approx(released.lease.profile.cores, 6.4));
        assert_eq!(released.lease.asked_cores, Some(8.0));
        assert_eq!(granted(&ledger.tick(3_000, &idle(), &alive())), [3]);
    }

    #[test]
    fn test_oldest_queued_lease_shrinks_first() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 4.0, 0))
            .unwrap();
        ledger
            .enqueue(shrinkable(3, timed(8.0, 300), 1.0, 0))
            .unwrap();
        // Lease 2 takes all 6.4 free cores; lease 3 would have started on fewer.
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        assert!(approx(cores_of(&ledger, 2), 6.4));
    }

    #[test]
    fn test_backfill_shrinks_only_into_room_the_head_leaves() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        // The head needs 10 cores, so it starts once lease 1 ends at 300 s, takes 12 of 14.4
        // and leaves 2.4 for jobs still running then.
        ledger
            .enqueue(shrinkable(2, timed(12.0, 300), 10.0, 0))
            .unwrap();
        ledger
            .enqueue(shrinkable(3, timed(6.0, 600), 1.0, 0))
            .unwrap();
        ledger
            .enqueue(shrinkable(4, timed(2.0, 600), 1.0, 0))
            .unwrap();

        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [3]);
        assert!(approx(cores_of(&ledger, 3), 2.4));
        let verdict = ledger.verdict_for(LeaseId(4), &idle(), 1_000).unwrap();
        assert!(has_reason(&verdict, "delay lease 2"), "{verdict:?}");
    }

    #[test]
    fn test_shrunk_backfill_is_expected_to_run_longer() {
        let start = |est_secs: u64| {
            let mut ledger = Ledger::new(settings());
            enqueue(&mut ledger, 1, 8.0, 300, 0);
            ledger.tick(0, &idle(), &alive());
            // The head starts at 300 s with 14 of 14.4 cores, leaving 0.4.
            ledger
                .enqueue(shrinkable(2, timed(14.0, 300), 14.0, 0))
                .unwrap();
            ledger
                .enqueue(shrinkable(3, timed(8.0, est_secs), 1.0, 0))
                .unwrap();
            granted(&ledger.tick(1_000, &idle(), &alive()))
        };
        // On 6.4 of 8 cores, 200 s become 250 s and end before the head starts; 250 s
        // become 312.5 s and would delay it.
        assert_eq!(start(200), [3]);
        assert!(start(250).is_empty());
    }

    #[test]
    fn test_can_fit_reports_the_cores_it_would_grant() {
        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());

        let verdict = ledger.can_fit(
            &profile(8.0, 1_000),
            Some(4.0),
            None,
            LeaseKind::Normal,
            &idle(),
            0,
        );
        assert!(verdict.fits);
        assert_eq!(verdict.reasons, ["would be granted 6.4 of 8.0 cores"]);
        let verdict = ledger.can_fit(
            &profile(8.0, 1_000),
            None,
            None,
            LeaseKind::Normal,
            &idle(),
            0,
        );
        assert!(!verdict.fits);
    }

    #[test]
    fn test_shrunk_lease_counts_as_what_it_asked_for_beside_a_benchmark() {
        let mut ledger = Ledger::new(settings());
        let big = queued_lease(1, "big", profile(14.2, 0), LeaseKind::Normal, 0);
        ledger.enqueue(big).unwrap();
        ledger.tick(0, &idle(), &alive());
        // Shrunk to 0.2 cores it looks low-impact, but it asked for a full core.
        ledger
            .enqueue(shrinkable(2, profile(1.0, 0), 0.1, 0))
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        assert!(approx(cores_of(&ledger, 2), 0.2));
        ledger.release(LeaseId(1), &session("big"), 2_000).unwrap();

        let verdict = can_fit_benchmark(&ledger, 3_000);
        assert!(
            has_reason(&verdict, "1 other lease(s) still active"),
            "{verdict:?}"
        );
    }

    /// A normal 2-core lease asking for `ram_mb` that may start with as little as `min_ram_mb`.
    fn ram_shrinkable(id: i64, ram_mb: u64, min_ram_mb: u64, est_secs: u64) -> Lease {
        let asked = JobProfile {
            est_secs,
            ..profile(2.0, ram_mb)
        };
        Lease {
            asked_ram_mb: Some(ram_mb),
            min_ram_mb: Some(min_ram_mb),
            ..shrinkable(id, asked, 2.0, 0)
        }
    }

    /// A ledger whose lease 1 holds `cores` and 23,200 MB for 300 s: 6,291 of the 29,491 MB
    /// usable are free, 6,144 in whole steps.
    fn short_of_ram(cores: f32) -> Ledger {
        let mut ledger = Ledger::new(settings());
        let holding = queued_lease(1, "x", profile(cores, 23_200), LeaseKind::Normal, 0);
        ledger.enqueue(holding).unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1]);
        ledger
    }

    fn ram_of(ledger: &Ledger, id: i64) -> u64 {
        let mut leases = ledger.leases().iter();
        let lease = leases.find(|lease| lease.id.0 == id).unwrap();
        lease.profile.ram_mb
    }

    #[test]
    fn test_head_shrinks_to_the_free_ram() {
        let mut ledger = short_of_ram(2.0);
        ledger
            .enqueue(ram_shrinkable(2, 8_192, 2_048, 300))
            .unwrap();

        let transitions = ledger.tick(1_000, &idle(), &alive());
        assert_eq!(granted(&transitions), [2]);
        assert_eq!(transitions[0].reason, "granted 6.0 of 8.0 GB RAM");
        let shrunk_to = transitions[0].shrunk_to.unwrap();
        assert_eq!((shrunk_to.cores, shrunk_to.ram_mb), (2.0, 6_144));
        assert_eq!(ram_of(&ledger, 2), 6_144);
        assert_eq!(ledger.leases()[1].asked_profile().ram_mb, 8_192);
        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert_eq!(verdict.reasons, ["granted 6.0 of 8.0 GB RAM"]);
    }

    #[test]
    fn test_head_shrinks_both_cores_and_ram() {
        let mut ledger = short_of_ram(8.0);
        ledger
            .enqueue(Lease {
                asked_ram_mb: Some(8_192),
                min_ram_mb: Some(2_048),
                ..shrinkable(2, profile(8.0, 8_192), 4.0, 0)
            })
            .unwrap();
        let transitions = ledger.tick(1_000, &idle(), &alive());
        assert_eq!(
            transitions[0].reason,
            "granted 6.4 of 8.0 cores and 6.0 of 8.0 GB RAM"
        );
        assert!(approx(cores_of(&ledger, 2), 6.4));
        assert_eq!(ram_of(&ledger, 2), 6_144);
    }

    #[test]
    fn test_request_below_its_ram_minimum_waits() {
        let mut ledger = short_of_ram(2.0);
        ledger
            .enqueue(ram_shrinkable(2, 8_192, 7_000, 300))
            .unwrap();

        assert!(granted(&ledger.tick(1_000, &idle(), &alive())).is_empty());
        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert!(
            has_reason(
                &verdict,
                "RAM: 8192 MB requested (at least 7000), 6291 MB free"
            ),
            "{verdict:?}"
        );
        assert_eq!(verdict.wait_estimate_secs, Some(299));
        assert_eq!(ram_of(&ledger, 2), 8_192);
    }

    #[test]
    fn test_ram_without_a_minimum_fits_whole_or_waits() {
        let mut ledger = short_of_ram(2.0);
        // Its cores may shrink, which says nothing about its RAM.
        ledger
            .enqueue(shrinkable(2, profile(8.0, 8_192), 1.0, 0))
            .unwrap();
        assert!(granted(&ledger.tick(1_000, &idle(), &alive())).is_empty());
        let verdict = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert!(
            has_reason(&verdict, "RAM: 8192 MB requested, 6291 MB free"),
            "{verdict:?}"
        );
    }

    #[test]
    fn test_benchmark_never_shrinks_its_ram() {
        let kind = LeaseKind::BenchmarkExclusive;
        let loaded = snapshot(0.0, 23_200, None);
        let whole = "RAM: 8192 MB requested, 6291 MB free";
        let asked = profile(2.0, 8_192);
        let verdict = Ledger::new(settings()).can_fit(&asked, None, Some(1_024), kind, &loaded, 0);
        assert!(has_reason(&verdict, whole), "{verdict:?}");

        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(Lease {
                kind,
                ..ram_shrinkable(1, 8_192, 1_024, 300)
            })
            .unwrap();
        assert!(granted(&ledger.tick(0, &loaded, &alive())).is_empty());
        let verdict = ledger.verdict_for(LeaseId(1), &loaded, 0).unwrap();
        assert!(has_reason(&verdict, whole), "{verdict:?}");
    }

    #[test]
    fn test_release_of_a_ram_shrunk_lease_frees_what_it_held() {
        let mut ledger = short_of_ram(2.0);
        ledger
            .enqueue(ram_shrinkable(2, 8_192, 2_048, 300))
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        ledger
            .enqueue(queued_lease(
                3,
                "y",
                profile(2.0, 6_144),
                LeaseKind::Normal,
                1_000,
            ))
            .unwrap();
        assert!(granted(&ledger.tick(2_000, &idle(), &alive())).is_empty());

        let released = ledger.release(LeaseId(2), &session("s"), 3_000).unwrap();
        assert_eq!(released.lease.profile.ram_mb, 6_144);
        assert_eq!(released.lease.asked_ram_mb, Some(8_192));
        assert_eq!(granted(&ledger.tick(4_000, &idle(), &alive())), [3]);
        // 29,491 usable less 23,200 and 6,144: nothing more came back than it held.
        let left = ledger.room_with(&idle(), 10.0).ram_mb;
        assert!((left - 147.2).abs() < 1e-6, "{left}");
    }

    #[test]
    fn test_backfill_shrinks_ram_only_into_room_the_head_leaves() {
        let mut ledger = Ledger::new(settings());
        let holding = queued_lease(1, "x", profile(2.0, 16_000), LeaseKind::Normal, 0);
        ledger.enqueue(holding).unwrap();
        ledger.tick(0, &idle(), &alive());
        // The head needs 24,000 MB, so it starts once lease 1 ends at 300 s, takes 28,000 of
        // 29,491 and leaves 1,491 for jobs still running then. 13,491 MB are free until then.
        ledger
            .enqueue(ram_shrinkable(2, 28_000, 24_000, 300))
            .unwrap();
        ledger
            .enqueue(ram_shrinkable(3, 8_192, 1_024, 600))
            .unwrap();
        ledger
            .enqueue(ram_shrinkable(4, 2_048, 1_024, 600))
            .unwrap();
        ledger
            .enqueue(ram_shrinkable(5, 8_192, 1_024, 100))
            .unwrap();

        // Lease 3 outlasts the head's start, lease 4 finds nothing left beside it, and lease 5
        // ends before it.
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [3, 5]);
        assert_eq!(ram_of(&ledger, 3), 1_280);
        assert_eq!(ram_of(&ledger, 5), 8_192);
        let verdict = ledger.verdict_for(LeaseId(4), &idle(), 1_000).unwrap();
        assert!(has_reason(&verdict, "delay lease 2"), "{verdict:?}");
        let head = ledger.verdict_for(LeaseId(2), &idle(), 1_000).unwrap();
        assert_eq!(head.wait_estimate_secs, Some(299));
    }

    #[test]
    fn test_ram_shrunk_backfill_is_expected_to_run_longer() {
        let start = |est_secs: u64| {
            let mut ledger = short_of_ram(2.0);
            // The head starts at 300 s with 29,000 of 29,491 MB, leaving less than lease 3's
            // minimum.
            ledger
                .enqueue(ram_shrinkable(2, 29_000, 29_000, 300))
                .unwrap();
            ledger
                .enqueue(ram_shrinkable(3, 8_192, 512, est_secs))
                .unwrap();
            granted(&ledger.tick(1_000, &idle(), &alive()))
        };
        // On 6,144 of 8,192 MB, 200 s become 267 s and end before the head starts; 230 s
        // become 307 s and would delay it.
        assert_eq!(start(200), [3]);
        assert!(start(230).is_empty());
    }

    #[test]
    fn test_can_fit_reports_the_ram_it_would_grant() {
        let ledger = short_of_ram(2.0);
        let asked = profile(2.0, 8_192);
        let can_fit =
            |min_ram_mb| ledger.can_fit(&asked, None, min_ram_mb, LeaseKind::Normal, &idle(), 0);
        let verdict = can_fit(Some(2_048));
        assert!(verdict.fits);
        assert_eq!(verdict.reasons, ["would be granted 6.0 of 8.0 GB RAM"]);
        assert!(!can_fit(None).fits);
        assert!(!can_fit(Some(7_000)).fits);
    }

    #[test]
    fn test_shrink_note_names_ram_in_mb_when_the_tenths_match() {
        let note = |granted, asked| shrink_note(&profile(2.0, granted), &profile(2.0, asked));
        assert_eq!(
            note(8_960, 9_000).as_deref(),
            Some("granted 8960 of 9000 MB RAM")
        );
        assert_eq!(
            note(2_048, 4_096).as_deref(),
            Some("granted 2.0 of 4.0 GB RAM")
        );
        assert_eq!(note(4_096, 4_096), None);
    }

    #[test]
    fn test_ram_shrunk_lease_counts_as_what_it_asked_for_beside_a_benchmark() {
        let mut ledger = Ledger::new(settings());
        let big = queued_lease(1, "big", profile(1.0, 29_100), LeaseKind::Normal, 0);
        ledger.enqueue(big).unwrap();
        ledger.tick(0, &idle(), &alive());
        // Shrunk to 256 MB it looks low-impact, but it asked for 512.
        ledger
            .enqueue(Lease {
                asked_ram_mb: Some(512),
                min_ram_mb: Some(100),
                ..shrinkable(2, profile(0.25, 512), 0.25, 0)
            })
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        assert_eq!(ram_of(&ledger, 2), 256);
        ledger.release(LeaseId(1), &session("big"), 2_000).unwrap();

        let verdict = can_fit_benchmark(&ledger, 3_000);
        assert!(
            has_reason(&verdict, "1 other lease(s) still active"),
            "{verdict:?}"
        );
    }

    #[test]
    fn test_growing_cores_leaves_shrunk_ram_alone() {
        let mut ledger = short_of_ram(10.0);
        ledger
            .enqueue(Lease {
                asked_ram_mb: Some(8_192),
                min_ram_mb: Some(2_048),
                ..shrinkable_in(2, "a", profile(8.0, 8_192), 2.0)
            })
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        ledger.release(LeaseId(1), &session("x"), 2_000).unwrap();

        assert_eq!(grow(&mut ledger, 2, 8.0, 7.0, 300_000), Some(8.0));
        let lease = &ledger.leases()[0];
        assert_eq!(lease.profile.ram_mb, 6_144);
        assert_eq!(lease.resizes[0].to_ram_mb, None);
        assert_eq!(lease.granted_profile().ram_mb, 6_144);
    }

    fn cores(cores: f32) -> Size {
        Size {
            cores: Some(cores),
            ram_mb: None,
        }
    }

    fn ram(ram_mb: u64) -> Size {
        Size {
            cores: None,
            ram_mb: Some(ram_mb),
        }
    }

    /// An 8-core normal lease that may go down to 2 cores, granted at 0 ms.
    fn granted_lowerable(ledger: &mut Ledger) {
        ledger
            .enqueue(shrinkable(1, timed(8.0, 3_600), 2.0, 0))
            .unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1]);
    }

    #[test]
    fn test_queued_lease_starts_on_the_tick_after_a_lowering() {
        let mut ledger = Ledger::new(settings());
        granted_lowerable(&mut ledger);
        // 14.4 usable cores minus the 8.0 lease 1 holds leaves 6.4, short of 8.
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 8.0, 0))
            .unwrap();
        renew_all(&mut ledger, 300_000);
        assert!(granted(&ledger.tick(300_000, &idle(), &alive())).is_empty());

        let resize = ledger
            .resize(LeaseId(1), &cores(3.5), &cores(2.6), &idle(), 300_500)
            .unwrap()
            .unwrap();
        assert_eq!(
            resize,
            LeaseResize {
                at_ms: 300_500,
                from_cores: 8.0,
                to_cores: 3.5,
                cause: ResizeCause::MeasuredBelow,
                measured_cores: Some(2.6),
                from_ram_mb: None,
                to_ram_mb: None,
                measured_ram_mb: None,
            }
        );
        let lease = &ledger.leases()[0];
        assert_eq!(lease.profile.cores, 3.5);
        assert_eq!(lease.asked_cores, Some(8.0));
        assert_eq!(lease.min_cores, Some(2.0));
        assert_eq!(lease.resizes, [resize]);

        assert_eq!(granted(&ledger.tick(301_000, &idle(), &alive())), [2]);
        assert_eq!(cores_of(&ledger, 2), 8.0);
    }

    #[test]
    fn test_resize_refuses_benchmarks_missing_minimums_and_sizes_below_them() {
        let resize = |ledger: &mut Ledger, to| {
            let done = ledger.resize(LeaseId(1), &cores(to), &Size::default(), &idle(), 1_000)?;
            Ok(done.map(|done| done.to_cores))
        };
        let mut ledger = Ledger::new(settings());
        granted_lowerable(&mut ledger);
        let refused = Err(LedgerError::NotResizable(LeaseId(1)));
        assert_eq!(resize(&mut ledger, 1.5), refused);
        // The size it has already: nothing to record.
        assert_eq!(resize(&mut ledger, 8.0), Ok(None));
        assert_eq!(resize(&mut ledger, 2.0), Ok(Some(2.0)));
        assert_eq!(resize(&mut ledger, 2.0), Ok(None));
        assert_eq!(ledger.leases()[0].resizes.len(), 1);

        let mut ledger = Ledger::new(settings());
        let mut bench = shrinkable(1, profile(8.0, 1_000), 2.0, 0);
        bench.kind = LeaseKind::BenchmarkExclusive;
        ledger.enqueue(bench).unwrap();
        // Granted once the machine has been quiet for its 10 s window.
        assert_eq!(tick_seconds(&mut ledger, 0, 11, 0.0), [1]);
        assert_eq!(resize(&mut ledger, 4.0), refused);
        assert_eq!(cores_of(&ledger, 1), 8.0);

        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 8.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        assert_eq!(resize(&mut ledger, 4.0), refused);

        let mut ledger = Ledger::new(settings());
        enqueue(&mut ledger, 1, 12.0, 300, 0);
        ledger.tick(0, &idle(), &alive());
        ledger
            .enqueue(shrinkable(2, timed(8.0, 300), 8.0, 0))
            .unwrap();
        let mut other =
            |id| ledger.resize(LeaseId(id), &cores(4.0), &Size::default(), &idle(), 1_000);
        assert_eq!(other(2), Err(LedgerError::NotActive(LeaseId(2))));
        assert_eq!(other(9), Err(LedgerError::NotFound(LeaseId(9))));
    }

    /// [`shrinkable`], held by `session`.
    fn shrinkable_in(id: i64, session: &str, profile: JobProfile, min_cores: f32) -> Lease {
        Lease {
            holder: holder(session),
            ..shrinkable(id, profile, min_cores, 0)
        }
    }

    /// A sample at `now_ms` in which each of `sessions` uses its cores by the 10 s average and
    /// nothing else runs. Use exact sixteenths of the 16 cores, so the CPU share is exact.
    fn using(now_ms: i64, sessions: &[(&str, f32)]) -> Snapshot {
        let total: f32 = sessions.iter().map(|(_, cores)| cores).sum();
        Snapshot {
            taken_at_ms: now_ms,
            sessions: sessions
                .iter()
                .map(|(name, cores)| session_usage(name, *cores))
                .collect(),
            ..snapshot(total / 16.0 * 100.0, 0, None)
        }
    }

    fn grow(ledger: &mut Ledger, id: i64, wanted: f32, used: f32, now_ms: i64) -> Option<f32> {
        let sample = using(now_ms, &[("a", used)]);
        ledger
            .resize(LeaseId(id), &cores(wanted), &cores(used), &sample, now_ms)
            .unwrap()
            .map(|resize| resize.to_cores)
    }

    #[test]
    fn test_grow_takes_a_lease_shrunk_at_its_grant_back_to_its_asked_cores() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "x", timed(10.0, 300), 10.0))
            .unwrap();
        ledger
            .enqueue(shrinkable_in(2, "a", timed(8.0, 3_600), 2.0))
            .unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1, 2]);
        // 14.4 usable cores less lease 1's 10.
        assert!(approx(cores_of(&ledger, 2), 4.4));
        ledger.release(LeaseId(1), &session("x"), 1_000).unwrap();

        // It uses 7 cores; the watch wants 9.5, but it asked for 8.
        let sample = using(300_000, &[("a", 7.0)]);
        let resize = ledger
            .resize(LeaseId(2), &cores(9.5), &cores(7.0), &sample, 300_000)
            .unwrap()
            .unwrap();
        assert!(approx(resize.from_cores, 4.4), "{resize:?}");
        assert_eq!(
            (resize.to_cores, resize.cause, resize.measured_cores),
            (8.0, ResizeCause::MeasuredAbove, Some(7.0))
        );
        let lease = &ledger.leases()[0];
        assert_eq!(lease.profile.cores, 8.0);
        assert_eq!((lease.asked_cores, lease.min_cores), (Some(8.0), Some(2.0)));
        assert_eq!(lease.resizes, [resize]);
    }

    #[test]
    fn test_resize_for_answer_passes_the_asked_cores_as_far_as_the_room_allows() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "a", timed(8.0, 3_600), 2.0))
            .unwrap();
        ledger.tick(0, &idle(), &alive());

        let mut ask = |to| {
            ledger.resize_for_answer(
                LeaseId(1),
                &cores(to),
                ResizeCause::AskedMore,
                &idle(),
                1_000,
            )
        };
        let resize = ask(12.0).unwrap().unwrap();
        assert_eq!(
            (resize.from_cores, resize.to_cores, resize.cause),
            (8.0, 12.0, ResizeCause::AskedMore)
        );
        assert_eq!(resize.measured_cores, None);
        // 14.4 usable cores: the rest of an ask for 20 is not there.
        let resize = ask(20.0).unwrap().unwrap();
        assert!(approx(resize.to_cores, 14.4), "{resize:?}");
        assert_eq!(ask(20.0), Ok(None));
        assert_eq!(ask(1.0), Err(LedgerError::NotResizable(LeaseId(1))));
        assert_eq!(ledger.leases()[0].asked_cores, Some(8.0));
    }

    #[test]
    fn test_hold_marks_an_active_lease_and_refuses_a_queued_one() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "a", timed(14.0, 3_600), 14.0))
            .unwrap();
        ledger
            .enqueue(shrinkable_in(2, "b", timed(8.0, 3_600), 8.0))
            .unwrap();
        ledger.tick(0, &idle(), &alive());

        let held = ledger.hold(LeaseId(1), ResizeHold::Held).unwrap();
        assert_eq!(held.resize_hold, Some(ResizeHold::Held));
        assert_eq!(
            ledger.hold(LeaseId(2), ResizeHold::Pinned).unwrap_err(),
            LedgerError::NotActive(LeaseId(2))
        );
        assert_eq!(
            ledger.hold(LeaseId(3), ResizeHold::Held).unwrap_err(),
            LedgerError::NotFound(LeaseId(3))
        );
    }

    #[test]
    fn test_grow_takes_free_room_now_up_to_the_wanted_size() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "a", timed(8.0, 3_600), 2.0))
            .unwrap();
        ledger.tick(0, &idle(), &alive());
        assert_eq!(grow(&mut ledger, 1, 3.5, 2.5, 300_000), Some(3.5));
        // 5 cores used: 1.5 beyond its 3.5, and 9.4 of the 14.4 still free.
        assert_eq!(grow(&mut ledger, 1, 6.5, 5.0, 420_000), Some(6.5));
        assert_eq!(ledger.leases()[0].resizes.len(), 2);
    }

    #[test]
    fn test_grow_takes_only_its_own_overrun_when_nothing_is_free() {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "x", timed(10.0, 3_600), 10.0))
            .unwrap();
        ledger
            .enqueue(shrinkable_in(2, "a", timed(8.0, 3_600), 2.0))
            .unwrap();
        ledger.tick(0, &idle(), &alive());
        // At 6 cores it uses 1.6 beyond its 4.4, which admission counts already, and the
        // room is 1.6 short; it grows to what it uses, not to the 7.5 asked for, and the room
        // stays as it was.
        let room = |ledger: &Ledger| ledger.room_with(&using(300_000, &[("a", 6.0)]), 10.0).cores;
        assert!((room(&ledger) + 1.6).abs() < 1e-4, "{}", room(&ledger));
        assert_eq!(grow(&mut ledger, 2, 7.5, 6.0, 300_000), Some(6.0));
        assert!((room(&ledger) + 1.6).abs() < 1e-4, "{}", room(&ledger));
        // On the next check the same use leaves nothing to grow into.
        assert_eq!(grow(&mut ledger, 2, 7.5, 6.0, 420_000), None);
        assert_eq!(cores_of(&ledger, 2), 6.0);
    }

    /// Lease 1 (6 cores, session x, `x_secs` long) and lease 2 (8 cores asked, at least 2,
    /// session a, `a_secs` long, lowered to 3 cores at 1 s), with lease 3 (8 cores, at least
    /// 8, session c) queued behind them at 2 s.
    fn queue_behind_a_lowered_lease(x_secs: u64, a_secs: u64) -> Ledger {
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(shrinkable_in(1, "x", timed(6.0, x_secs), 6.0))
            .unwrap();
        ledger
            .enqueue(shrinkable_in(2, "a", timed(8.0, a_secs), 2.0))
            .unwrap();
        assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1, 2]);
        assert_eq!(grow(&mut ledger, 2, 3.0, 2.0, 1_000), Some(3.0));
        ledger
            .enqueue(Lease {
                requested_at_ms: 2_000,
                ..shrinkable_in(3, "c", timed(8.0, 300), 8.0)
            })
            .unwrap();
        renew_all(&mut ledger, 300_000);
        let sample = using(300_000, &[("a", 6.0)]);
        assert!(granted(&ledger.tick(300_000, &sample, &alive())).is_empty());
        ledger
    }

    #[test]
    fn test_grow_never_takes_room_the_queue_head_waits_for() {
        // Lease 1 ends at 1,800 s, when lease 3 fits with 0.4 cores to spare; lease 2 runs
        // until 3,600 s, so it may take those 0.4 beyond the 3 cores it overruns by, though
        // 2.4 are free now.
        let mut ledger = queue_behind_a_lowered_lease(1_800, 3_600);
        let sample = using(300_000, &[("a", 6.0)]);
        let wait = |ledger: &Ledger| {
            ledger
                .verdict_for(LeaseId(3), &sample, 300_000)
                .unwrap()
                .wait_estimate_secs
        };
        assert_eq!(wait(&ledger), Some(1_500));
        assert_eq!(grow(&mut ledger, 2, 7.5, 6.0, 300_000), Some(6.4));
        assert_eq!(wait(&ledger), Some(1_500));
    }

    #[test]
    fn test_grow_takes_free_room_when_it_ends_before_the_queue_head_starts() {
        // Lease 2 ends at 600 s and lease 3 starts then, whatever lease 2 holds until then.
        let mut ledger = queue_behind_a_lowered_lease(3_600, 600);
        assert_eq!(grow(&mut ledger, 2, 7.5, 6.0, 300_000), Some(7.5));
    }

    #[test]
    fn test_resize_never_grows_past_the_asked_size_or_without_a_minimum() {
        let grow_to = |ledger: &mut Ledger, wanted| {
            ledger.resize(LeaseId(1), &cores(wanted), &Size::default(), &idle(), 1_000)
        };
        let refused = Err(LedgerError::NotResizable(LeaseId(1)));
        let mut ledger = Ledger::new(settings());
        granted_lowerable(&mut ledger);
        // Granted all 8 it asked for.
        assert_eq!(grow_to(&mut ledger, 9.0), Ok(None));

        let mut ledger = Ledger::new(settings());
        let mut bench = shrinkable(1, profile(8.0, 1_000), 2.0, 0);
        bench.kind = LeaseKind::BenchmarkExclusive;
        bench.profile.cores = 4.0;
        ledger.enqueue(bench).unwrap();
        assert_eq!(tick_seconds(&mut ledger, 0, 11, 0.0), [1]);
        assert_eq!(grow_to(&mut ledger, 8.0), refused);

        let mut ledger = Ledger::new(settings());
        let mut old = queued_lease(1, "s", timed(4.0, 300), LeaseKind::Normal, 0);
        old.asked_cores = Some(8.0);
        ledger.enqueue(old).unwrap();
        ledger.tick(0, &idle(), &alive());
        assert_eq!(grow_to(&mut ledger, 8.0), refused);
    }

    /// Lease 2, which asked for 8,192 MB and may run on 2,048, on the 6,144 MB lease 1 left it
    /// at 1 s.
    fn shrunk_to_6_gb(est_secs: u64) -> Ledger {
        let mut ledger = short_of_ram(2.0);
        ledger
            .enqueue(Lease {
                holder: holder("a"),
                ..ram_shrinkable(2, 8_192, 2_048, est_secs)
            })
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        assert_eq!(ram_of(&ledger, 2), 6_144);
        ledger
    }

    /// A sample at `now_ms` in which session `a` holds `ram_mb` and nothing else runs.
    fn holding(now_ms: i64, ram_mb: u64) -> Snapshot {
        let mut usage = session_usage("a", 0.0);
        usage.usage.ram_mb = ram_mb;
        Snapshot {
            taken_at_ms: now_ms,
            sessions: vec![usage],
            ..snapshot(0.0, ram_mb, None)
        }
    }

    /// Proposes `wanted` MB for lease 2, measured at `used` MB.
    fn grow_ram(ledger: &mut Ledger, wanted: u64, used: u64) -> Option<LeaseResize> {
        let sample = holding(300_000, used);
        ledger
            .resize(LeaseId(2), &ram(wanted), &ram(used), &sample, 300_000)
            .unwrap()
    }

    #[test]
    fn test_resize_grows_a_ram_shrunk_lease_back_and_leaves_its_cores_alone() {
        let mut ledger = shrunk_to_6_gb(3_600);
        ledger.release(LeaseId(1), &session("x"), 2_000).unwrap();

        // It holds 7,000 MB; the watch wants 8,960, but it asked for 8,192.
        let resize = grow_ram(&mut ledger, 8_960, 7_000).unwrap();
        assert_eq!(
            (resize.from_ram_mb, resize.to_ram_mb, resize.measured_ram_mb),
            (Some(6_144), Some(8_192), Some(7_000))
        );
        assert_eq!(
            (resize.from_cores, resize.to_cores, resize.measured_cores),
            (2.0, 2.0, None)
        );
        assert_eq!(resize.cause, ResizeCause::MeasuredAbove);
        let lease = &ledger.leases()[0];
        assert_eq!((lease.profile.cores, lease.profile.ram_mb), (2.0, 8_192));
        assert_eq!(lease.resizes, [resize]);
        // Its expected end and its history still know what it started on.
        assert_eq!(lease.granted_profile().ram_mb, 6_144);
        assert_eq!(lease.asked_profile().ram_mb, 8_192);
    }

    #[test]
    fn test_resize_grows_ram_in_whole_steps_into_what_is_free() {
        // 29,491 usable MB less 23,200 and 6,144 leave 147 free, which its own 856 MB of
        // overrun take: it may reach the 7,000 it holds, which is 6,912 in whole steps.
        let mut ledger = shrunk_to_6_gb(3_600);
        let resize = grow_ram(&mut ledger, 8_192, 7_000).unwrap();
        assert_eq!(resize.to_ram_mb, Some(6_912));
        // At 6,200 MB there is no whole step to take.
        let mut ledger = shrunk_to_6_gb(3_600);
        assert_eq!(grow_ram(&mut ledger, 7_936, 6_200), None);
        assert!(ledger.leases()[1].resizes.is_empty());
    }

    #[test]
    fn test_resize_never_grows_ram_into_what_the_queue_head_waits_for() {
        // Lease 1 gives its 12,000 MB back at 300 s, when the 22,500 of lease 3 fit beside the
        // 6,144 of lease 2 with 847 to spare. If lease 2 still runs then it may take three
        // steps of those, though 11,347 are free now.
        let grown = |est_secs| {
            let mut ledger = Ledger::new(settings());
            let first = queued_lease(1, "x", profile(2.0, 12_000), LeaseKind::Normal, 0);
            ledger.enqueue(first).unwrap();
            let lease = Lease {
                holder: holder("a"),
                ..ram_shrinkable(2, 8_192, 2_048, est_secs)
            };
            ledger.enqueue(lease).unwrap();
            assert_eq!(granted(&ledger.tick(0, &idle(), &alive())), [1, 2]);
            ledger
                .resize(LeaseId(2), &ram(6_144), &ram(4_000), &idle(), 1_000)
                .unwrap();
            let head = queued_lease(3, "c", profile(2.0, 22_500), LeaseKind::Normal, 2_000);
            ledger.enqueue(head).unwrap();
            let sample = holding(10_000, 6_144);
            assert!(granted(&ledger.tick(10_000, &sample, &alive())).is_empty());
            ledger
                .resize(LeaseId(2), &ram(8_192), &ram(6_300), &sample, 10_000)
                .unwrap()
                .and_then(|resize| resize.to_ram_mb)
        };
        assert_eq!(grown(3_600), Some(6_912));
        // Ending before the head starts, it takes what is free until then.
        assert_eq!(grown(100), Some(8_192));
    }

    #[test]
    fn test_resize_changes_both_resources_in_one_record() {
        let mut ledger = short_of_ram(10.0);
        ledger
            .enqueue(Lease {
                asked_ram_mb: Some(8_192),
                min_ram_mb: Some(2_048),
                ..shrinkable_in(2, "a", profile(4.0, 8_192), 1.0)
            })
            .unwrap();
        assert_eq!(granted(&ledger.tick(1_000, &idle(), &alive())), [2]);
        ledger.release(LeaseId(1), &session("x"), 2_000).unwrap();

        let mut resize = |to_cores, to_ram_mb| {
            let to = Size {
                cores: Some(to_cores),
                ram_mb: Some(to_ram_mb),
            };
            let measured = Size {
                cores: Some(1.5),
                ram_mb: Some(6_300),
            };
            ledger
                .resize(LeaseId(2), &to, &measured, &idle(), 300_000)
                .unwrap()
                .unwrap()
        };
        // Fewer cores and more RAM: something grew, so the cause says above.
        let mixed = resize(2.0, 7_936);
        assert_eq!((mixed.from_cores, mixed.to_cores), (4.0, 2.0));
        assert_eq!(
            (mixed.from_ram_mb, mixed.to_ram_mb),
            (Some(6_144), Some(7_936))
        );
        assert_eq!(
            (mixed.measured_cores, mixed.measured_ram_mb),
            (Some(1.5), Some(6_300))
        );
        assert_eq!(mixed.cause, ResizeCause::MeasuredAbove);
        let lower = resize(1.0, 4_096);
        assert_eq!((lower.to_cores, lower.to_ram_mb), (1.0, Some(4_096)));
        assert_eq!(lower.cause, ResizeCause::MeasuredBelow);
        assert_eq!(ledger.leases()[0].resizes, [mixed, lower]);
    }

    #[test]
    fn test_resize_lowers_before_it_grows_into_the_room() {
        // Lease 3 needs the cores lease 2 gives up, and 4,000 MB; only then may lease 2 grow
        // its RAM, into what lease 3 leaves.
        let mut ledger = Ledger::new(settings());
        ledger
            .enqueue(Lease {
                asked_ram_mb: Some(24_576),
                min_ram_mb: Some(2_048),
                ..shrinkable_in(2, "a", profile(10.0, 24_576), 2.0)
            })
            .unwrap();
        ledger.tick(0, &idle(), &alive());
        ledger
            .resize(LeaseId(2), &ram(20_480), &ram(9_000), &idle(), 1_000)
            .unwrap();
        ledger
            .enqueue(queued_lease(
                3,
                "c",
                profile(8.0, 8_000),
                LeaseKind::Normal,
                2_000,
            ))
            .unwrap();
        assert!(granted(&ledger.tick(10_000, &idle(), &alive())).is_empty());

        let to = Size {
            cores: Some(4.0),
            ram_mb: Some(24_576),
        };
        let resize = ledger
            .resize(LeaseId(2), &to, &Size::default(), &idle(), 10_000)
            .unwrap()
            .unwrap();
        assert_eq!((resize.to_cores, resize.to_ram_mb), (4.0, Some(21_248)));
        assert_eq!(granted(&ledger.tick(11_000, &idle(), &alive())), [3]);
    }

    #[test]
    fn test_resize_refuses_ram_below_a_named_minimum() {
        let mut ledger = shrunk_to_6_gb(3_600);
        let mut lower = |mb| ledger.resize(LeaseId(2), &ram(mb), &Size::default(), &idle(), 2_000);
        assert_eq!(lower(1_792), Err(LedgerError::NotResizable(LeaseId(2))));
        let lowered = lower(2_048).unwrap().unwrap();
        assert_eq!(lowered.to_ram_mb, Some(2_048));
        assert_eq!(lowered.cause, ResizeCause::MeasuredBelow);
    }

    #[test]
    fn test_resize_for_answer_grows_ram_past_what_was_asked_for() {
        let mut ledger = shrunk_to_6_gb(3_600);
        ledger.release(LeaseId(1), &session("x"), 2_000).unwrap();
        let resize = ledger
            .resize_for_answer(
                LeaseId(2),
                &ram(10_000),
                ResizeCause::AskedMore,
                &idle(),
                3_000,
            )
            .unwrap()
            .unwrap();
        // A size that fits whole is not rounded.
        assert_eq!(resize.to_ram_mb, Some(10_000));
        assert_eq!(
            (resize.cause, resize.measured_ram_mb),
            (ResizeCause::AskedMore, None)
        );
        assert_eq!(ledger.leases()[0].asked_profile().ram_mb, 8_192);
    }

    /// A Mac with 20,000 MB in use, 6,000 of it wired. Of 29,491 usable MB, 23,491 are free, and
    /// 9,491 when nothing counts as reclaimable.
    fn mac(pressure: PressureLevel) -> Snapshot {
        let mut machine = snapshot(0.0, 20_000, Some(unified_gpu(0.0, 0)));
        machine.memory.reclaimable_mb = 14_000;
        machine.memory.pressure = Some(pressure);
        machine
    }

    fn enqueue_ram(ledger: &mut Ledger, id: i64, ram_mb: u64) {
        let build = JobProfile {
            ram_mb,
            ..timed(1.0, 600)
        };
        let lease = queued_lease(id, "build", build, LeaseKind::Normal, 0);
        ledger.enqueue(lease).unwrap();
    }

    fn gpu_job(ram_mb: u64) -> JobProfile {
        JobProfile {
            gpu_pct: 50.0,
            ..profile(1.0, ram_mb)
        }
    }

    fn enqueue_gpu(ledger: &mut Ledger, id: i64, ram_mb: u64) {
        let lease = queued_lease(id, "gpu", gpu_job(ram_mb), LeaseKind::Normal, 0);
        ledger.enqueue(lease).unwrap();
    }

    #[test]
    fn test_at_warning_a_gpu_head_waits_and_builds_start_only_beside_it() {
        let warning = mac(PressureLevel::Warning);
        let mut ledger = Ledger::new(settings());
        enqueue_gpu(&mut ledger, 1, 12_000);
        enqueue_ram(&mut ledger, 2, 8_000);
        enqueue_ram(&mut ledger, 3, 8_000);
        // 23,491 less the head's 12,000 leave room for one 8,000 MB build, not for two.
        assert_eq!(granted(&ledger.tick(0, &warning, &alive())), [2]);
        assert!(granted(&ledger.tick(1_000, &warning, &alive())).is_empty());

        let head = ledger.verdict_for(LeaseId(1), &warning, 1_000).unwrap();
        assert!(has_reason(&head, REASON_MEMORY_PRESSURE), "{head:?}");
        assert!(!has_reason(&head, REASON_BEYOND_LEASES), "{head:?}");
        assert_eq!(head.wait_estimate_secs, None);
        let build = ledger.verdict_for(LeaseId(3), &warning, 1_000).unwrap();
        assert!(has_reason(&build, "delay lease 1"), "{build:?}");
        assert!(!has_reason(&build, REASON_MEMORY_PRESSURE), "{build:?}");

        let normal = mac(PressureLevel::Normal);
        assert_eq!(granted(&ledger.tick(2_000, &normal, &alive())), [1]);
    }

    #[test]
    fn test_at_warning_builds_in_one_pass_never_take_the_same_ram() {
        let mut ledger = Ledger::new(settings());
        enqueue_ram(&mut ledger, 1, 14_000);
        enqueue_ram(&mut ledger, 2, 14_000);
        let warning = mac(PressureLevel::Warning);
        assert_eq!(granted(&ledger.tick(0, &warning, &alive())), [1]);
    }

    #[test]
    fn test_at_warning_a_build_takes_its_ram_from_a_gpu_job_too() {
        let warning = mac(PressureLevel::Warning);
        let mut alone = Ledger::new(settings());
        enqueue_gpu(&mut alone, 1, 5_000);
        assert_eq!(granted(&alone.tick(0, &warning, &alive())), [1]);

        let mut behind_a_build = Ledger::new(settings());
        enqueue_ram(&mut behind_a_build, 1, 6_000);
        enqueue_gpu(&mut behind_a_build, 2, 5_000);
        assert_eq!(granted(&behind_a_build.tick(0, &warning, &alive())), [1]);
    }

    #[test]
    fn test_at_warning_a_benchmark_keeps_waiting_for_strict_room() {
        let warning = mac(PressureLevel::Warning);
        let ledger = Ledger::new(settings());
        let fit =
            |ram_mb, kind| ledger.can_fit(&profile(1.0, ram_mb), None, None, kind, &warning, 0);
        assert!(fit(12_000, LeaseKind::Normal).fits);
        let benchmark = fit(12_000, LeaseKind::BenchmarkExclusive);
        assert!(
            has_reason(&benchmark, REASON_MEMORY_PRESSURE),
            "{benchmark:?}"
        );
    }

    #[test]
    fn test_at_warning_a_gpu_job_larger_than_the_machine_still_says_so() {
        let verdict = Ledger::new(settings()).can_fit(
            &gpu_job(60_000),
            None,
            None,
            LeaseKind::Normal,
            &mac(PressureLevel::Warning),
            0,
        );
        assert!(has_reason(&verdict, REASON_BEYOND_LEASES), "{verdict:?}");
    }

    #[test]
    fn test_at_warning_a_gpu_job_behind_a_lease_waits_at_least_for_its_end() {
        let warning = mac(PressureLevel::Warning);
        let mut ledger = Ledger::new(settings());
        enqueue_ram(&mut ledger, 1, 14_000);
        ledger.tick(0, &warning, &alive());
        let verdict = ledger.can_fit(&gpu_job(12_000), None, None, LeaseKind::Normal, &warning, 0);
        assert_eq!(verdict.wait_estimate_secs, Some(600));
    }

    #[test]
    fn test_at_warning_a_lease_grows_within_its_own_budget() {
        let grown = |job: JobProfile| {
            let mut ledger = Ledger::new(settings());
            let lease = Lease {
                asked_ram_mb: Some(12_000),
                min_cores: Some(1.0),
                min_ram_mb: Some(2_000),
                ..active_lease(1, "s", job)
            };
            ledger.restore(lease, 0).unwrap();
            let warning = mac(PressureLevel::Warning);
            ledger
                .resize(LeaseId(1), &ram(12_000), &ram(12_000), &warning, 1_000)
                .unwrap();
            ledger.leases()[0].profile.ram_mb
        };
        assert_eq!(grown(profile(1.0, 8_000)), 12_000);
        // 9,491 MB in whole steps of 256.
        assert_eq!(grown(gpu_job(8_000)), 9_472);
    }

    #[test]
    fn test_ceiling_at_warning_is_the_one_at_normal_pressure() {
        let mut ledger = Ledger::new(settings());
        enqueue_ram(&mut ledger, 1, 8_000);
        ledger.tick(0, &mac(PressureLevel::Normal), &alive());
        assert_eq!(
            ledger.ceiling(&mac(PressureLevel::Warning)),
            ledger.ceiling(&mac(PressureLevel::Normal))
        );
    }
}
