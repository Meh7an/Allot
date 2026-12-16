//! Resizing a running lease to what it measures, so a long run that settles below its
//! reservation gives the room back while it still runs, and one that needs more than it holds
//! takes it back.
//!
//! Each normal lease keeps a window of its session's 10 s averages. A check is due
//! [`ResizeRule::delay_ms`] after the grant and every [`ResizeRule::interval_ms`] after the
//! last check. It reads a full window and lowers the lease when the window's mean and every
//! average in it stay below the reservation less the gap; the lease goes to the mean plus the
//! margin, rounded up to half a core, never below its `min_cores`. The gap and the rounding
//! keep a lowered lease from being lowered again by the next window's noise.
//!
//! A lease below its asked cores, shrunk at its grant or lowered here, grows when the window's
//! mean is above its reservation: to the mean plus the margin, rounded up the same way, never
//! beyond its asked cores. The watch only proposes the size; [`crate::ledger::Ledger::resize`]
//! takes no more than the room free now and what the queue head leaves. A lease granted all it
//! asked for never grows, and its use beyond the reservation counts live as before.
//!
//! RAM only grows. A lease below its asked RAM keeps a second window, of the memory it holds,
//! and grows when the window's peak is above its reservation: to the peak plus
//! [`ResizeRule::ram_margin`], rounded up to [`RAM_STEP_MB`]. The peak rules, not the mean,
//! since memory that does not fit fails a run rather than slowing it. One check reads both
//! windows and proposes one resize.
//!
//! Only what is measured completely is lowered. A sample is incomplete while the session holds
//! another active lease, no bound command of the lease runs, or the session has a measurement
//! gap, and an incomplete sample empties the window. The RAM window takes a sample with a gap,
//! and the figures of a whole session: a peak that misses something is still the least the
//! lease needs. Benchmarks are never lowered, nor leases from before minimums were recorded.
//!
//! Answers to a resize hold a lease: a [`ResizeHold::Held`] lease is not resized again in its
//! run, and a [`ResizeHold::Pinned`] one, whose job's size is pinned, is never lowered but
//! grows back up to the pin, its asked size.

use std::{collections::VecDeque, time::Duration};

use allot_shared::{
    config::ResizeConfig,
    types::{Lease, LeaseId, LeaseKind, LeaseMemory, LeaseState, ResizeHold, Snapshot},
};

use crate::{admission::RAM_STEP_MB, binding, ledger::Size, process::ProcessTable};

/// Resized cores are rounded up to a multiple of this.
pub const RESIZE_STEP_CORES: f32 = 0.5;

// Keeps a value that is a multiple of the step from rounding up to the next one.
const EPSILON: f64 = 1e-6;

/// When and how far a lease is resized, from the `[resize]` config, with times in
/// milliseconds and shares as fractions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeRule {
    /// How long after its grant a lease is first checked.
    pub delay_ms: i64,
    /// How long after one check the next one is due.
    pub interval_ms: i64,
    /// The stretch of samples a check reads.
    pub window_ms: i64,
    /// How far below its reservation, as a share of it, a lease's use must stay.
    pub gap: f64,
    /// The share added on top of the measured use.
    pub margin: f64,
    /// The share added on top of a RAM peak; `None` while RAM is not resized.
    pub ram_margin: Option<f64>,
}

impl ResizeRule {
    /// The rule `config` sets, or `None` when resizing is off.
    pub fn from_config(config: &ResizeConfig) -> Option<Self> {
        config.enabled.then(|| Self {
            delay_ms: millis(config.delay_secs),
            interval_ms: millis(config.interval_secs),
            window_ms: millis(config.window_secs),
            gap: f64::from(config.gap_pct) / 100.0,
            margin: f64::from(config.margin_pct) / 100.0,
            ram_margin: config
                .ram_enabled
                .then(|| f64::from(config.ram_margin_pct) / 100.0),
        })
    }

    /// The cores a lease reserving `reserved` with a floor of `min_cores` is lowered to after
    /// a window of `samples`, and their mean; `None` when it is not lowered.
    fn lowered(
        &self,
        samples: &VecDeque<Sample>,
        reserved: f32,
        min_cores: f32,
    ) -> Option<(f32, f32)> {
        let mean = mean(samples)?;
        let line = f64::from(reserved) * (1.0 - self.gap);
        if mean >= line || samples.iter().any(|sample| sample.value >= line) {
            return None;
        }
        let to_cores = round_up_to_step(mean * (1.0 + self.margin)).max(min_cores);
        (f64::from(to_cores) < f64::from(reserved) - EPSILON).then_some((to_cores, mean as f32))
    }

    /// The cores a lease reserving `reserved` that asked for `asked` wants to grow to after a
    /// window of `samples`, and their mean; `None` when it does not grow.
    fn grown(&self, samples: &VecDeque<Sample>, reserved: f32, asked: f32) -> Option<(f32, f32)> {
        let mean = mean(samples)?;
        if mean <= f64::from(reserved) + EPSILON {
            return None;
        }
        let to_cores = round_up_to_step(mean * (1.0 + self.margin)).min(asked);
        (f64::from(to_cores) > f64::from(reserved) + EPSILON).then_some((to_cores, mean as f32))
    }

    /// The cores `lease` with a floor of `min_cores` is resized to after a window of `samples`,
    /// and their mean; `None` when it keeps its size. A pinned lease is never lowered.
    fn resized_cores(
        &self,
        samples: &VecDeque<Sample>,
        lease: &Lease,
        min_cores: f32,
    ) -> Option<(f32, f32)> {
        let reserved = lease.profile.cores;
        let lowered = if lease.resize_hold == Some(ResizeHold::Pinned) {
            None
        } else {
            self.lowered(samples, reserved, min_cores)
        };
        lowered.or_else(|| self.grown(samples, reserved, lease.asked_profile().cores))
    }

    /// The RAM `lease` wants to grow to after a window of `samples`, and their peak, both in
    /// MB; `None` when it does not grow.
    fn grown_ram(&self, samples: &VecDeque<Sample>, lease: &Lease) -> Option<(u64, u64)> {
        let (reserved, asked) = (lease.profile.ram_mb, lease.asked_profile().ram_mb);
        // Whole MB counts, which a cast back keeps.
        let peak = samples.iter().map(|sample| sample.value).reduce(f64::max)?;
        if peak <= reserved as f64 {
            return None;
        }
        let to_mb = round_up(peak * (1.0 + self.ram_margin?), RAM_STEP_MB as f64) as u64;
        let to_mb = to_mb.min(asked);
        (to_mb > reserved).then_some((to_mb, peak as u64))
    }
}

fn mean(samples: &VecDeque<Sample>) -> Option<f64> {
    (!samples.is_empty())
        .then(|| samples.iter().map(|sample| sample.value).sum::<f64>() / samples.len() as f64)
}

fn millis(secs: u64) -> i64 {
    i64::try_from(Duration::from_secs(secs).as_millis()).unwrap_or(i64::MAX)
}

fn round_up_to_step(cores: f64) -> f32 {
    round_up(cores, f64::from(RESIZE_STEP_CORES)) as f32
}

fn round_up(value: f64, step: f64) -> f64 {
    ((value / step) - EPSILON).ceil().max(0.0) * step
}

/// A lease the watch found to resize.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Proposal {
    /// The lease.
    pub id: LeaseId,
    /// The size to lower it to, or the most it wants to grow to; a resource to leave alone is
    /// `None`.
    pub to: Size,
    /// What decided it: the mean of the window in cores, its peak in RAM.
    pub measured: Size,
}

/// The windows of the active leases that may be resized.
#[derive(Debug, Clone, Default)]
pub struct ResizeWatch {
    windows: Vec<Window>,
}

#[derive(Debug, Clone)]
struct Window {
    id: LeaseId,
    /// The session's 10 s averages, in cores.
    cores: Series,
    /// The most the lease held by each sample, in MB; empty while it holds all it asked for.
    ram: Series,
    /// The lease's peak at the previous sample, if the RAM window took that one.
    last_peak_mb: Option<u64>,
    next_check_ms: i64,
}

/// One resource's samples of a window.
#[derive(Debug, Clone, Default)]
struct Series {
    /// The reservation the samples were taken against; a change starts the series over.
    reserved: f64,
    /// When the current run of complete samples began.
    since_ms: Option<i64>,
    samples: VecDeque<Sample>,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at_ms: i64,
    value: f64,
}

impl ResizeWatch {
    /// An empty watch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one sample and returns the leases to resize now, with `memory` giving what each
    /// lease holds. A `None` rule turns the watch off and forgets every window.
    ///
    /// A lease returned but not resized is checked again one interval later.
    pub fn observe(
        &mut self,
        leases: &[Lease],
        snapshot: &Snapshot,
        table: &ProcessTable,
        memory: impl Fn(LeaseId) -> Option<LeaseMemory>,
        rule: Option<&ResizeRule>,
    ) -> Vec<Proposal> {
        let mut previous = std::mem::take(&mut self.windows);
        let Some(rule) = rule else {
            return Vec::new();
        };
        let now_ms = snapshot.taken_at_ms;
        let mut proposals = Vec::new();
        for lease in leases.iter().filter(|lease| is_resizable(lease)) {
            let (Some(granted_ms), Some(min_cores)) = (lease.granted_at_ms, lease.min_cores) else {
                continue;
            };
            let mut window = match previous.iter().position(|window| window.id == lease.id) {
                Some(at) => previous.swap_remove(at),
                None => Window::new(lease.id, granted_ms.saturating_add(rule.delay_ms)),
            };
            let alone = runs_alone(lease, leases, snapshot, table);
            window.take_cores(lease, alone, snapshot, rule);
            window.take_ram(lease, alone, &memory, now_ms, rule);
            let cores_full = window.cores.is_full(now_ms, rule.window_ms);
            let ram_full = window.ram.is_full(now_ms, rule.window_ms);
            if (cores_full || ram_full) && now_ms >= window.next_check_ms {
                window.next_check_ms = now_ms.saturating_add(rule.interval_ms);
                let cores = cores_full
                    .then(|| rule.resized_cores(&window.cores.samples, lease, min_cores))
                    .flatten();
                let ram = ram_full
                    .then(|| rule.grown_ram(&window.ram.samples, lease))
                    .flatten();
                if cores.is_some() || ram.is_some() {
                    proposals.push(Proposal {
                        id: lease.id,
                        to: Size {
                            cores: cores.map(|(to, _)| to),
                            ram_mb: ram.map(|(to, _)| to),
                        },
                        measured: Size {
                            cores: cores.map(|(_, mean)| mean),
                            ram_mb: ram.map(|(_, peak)| peak),
                        },
                    });
                }
            }
            self.windows.push(window);
        }
        proposals
    }
}

impl Window {
    fn new(id: LeaseId, next_check_ms: i64) -> Self {
        Self {
            id,
            cores: Series::default(),
            ram: Series::default(),
            last_peak_mb: None,
            next_check_ms,
        }
    }

    /// Takes the sample's cores, or empties their window when `alone` or the sample says they
    /// may be incomplete.
    fn take_cores(&mut self, lease: &Lease, alone: bool, snapshot: &Snapshot, rule: &ResizeRule) {
        self.cores.start_over_on(f64::from(lease.profile.cores));
        let measured = alone.then(|| measured_cores(lease, snapshot)).flatten();
        match measured {
            Some(cores) => self.cores.push(snapshot.taken_at_ms, cores, rule.window_ms),
            None => self.cores.forget(),
        }
    }

    /// Takes the most `lease` held since the previous sample, which is what it holds now or a
    /// peak that rose in between. Its peak may be from before the window, or another lease's
    /// work, while the previous sample was not taken.
    fn take_ram(
        &mut self,
        lease: &Lease,
        alone: bool,
        memory: impl Fn(LeaseId) -> Option<LeaseMemory>,
        now_ms: i64,
        rule: &ResizeRule,
    ) {
        self.ram.start_over_on(lease.profile.ram_mb as f64);
        let may_grow = lease.profile.ram_mb < lease.asked_profile().ram_mb;
        let measured = (alone && may_grow && rule.ram_margin.is_some())
            .then(|| memory(lease.id))
            .flatten();
        let Some(memory) = measured else {
            self.last_peak_mb = None;
            self.ram.forget();
            return;
        };
        let rose = self.last_peak_mb.is_some_and(|last| memory.peak_mb > last);
        let held_mb = if rose {
            memory.peak_mb.max(memory.current_mb)
        } else {
            memory.current_mb
        };
        self.last_peak_mb = Some(memory.peak_mb);
        self.ram.push(now_ms, held_mb as f64, rule.window_ms);
    }
}

impl Series {
    /// Starts over when the reservation is no longer the one the samples were taken against.
    fn start_over_on(&mut self, reserved: f64) {
        if self.reserved.to_bits() != reserved.to_bits() {
            self.reserved = reserved;
            self.forget();
        }
    }

    fn is_full(&self, now_ms: i64, window_ms: i64) -> bool {
        self.since_ms
            .is_some_and(|since| now_ms.saturating_sub(since) >= window_ms)
    }

    fn push(&mut self, at_ms: i64, value: f64, window_ms: i64) {
        self.since_ms.get_or_insert(at_ms);
        self.samples.push_back(Sample { at_ms, value });
        let oldest_ms = at_ms.saturating_sub(window_ms);
        while self
            .samples
            .front()
            .is_some_and(|sample| sample.at_ms < oldest_ms)
        {
            self.samples.pop_front();
        }
    }

    fn forget(&mut self) {
        self.since_ms = None;
        self.samples.clear();
    }
}

/// Whether `lease` is one resize may change: an active normal lease no answer held for the
/// rest of its run. One with no recorded minimum is skipped too, as it never shrinks at its
/// grant.
fn is_resizable(lease: &Lease) -> bool {
    lease.state == LeaseState::Active
        && lease.kind == LeaseKind::Normal
        && lease.resize_hold != Some(ResizeHold::Held)
}

/// Whether what is measured for `lease` is its own: a command bound to it runs, and its session
/// holds no other active lease, whose commands an older lease's figures include.
fn runs_alone(lease: &Lease, leases: &[Lease], snapshot: &Snapshot, table: &ProcessTable) -> bool {
    let shared = leases.iter().any(|other| {
        other.id != lease.id
            && other.state == LeaseState::Active
            && other.holder.session == lease.holder.session
    });
    !shared && binding::command_runs(lease, leases, table, snapshot.taken_at_ms)
}

/// The 10 s average of `lease`'s session, or `None` when the sample misses the session or shows
/// it with a measurement gap.
fn measured_cores(lease: &Lease, snapshot: &Snapshot) -> Option<f64> {
    let mut seen = false;
    let mut cores = 0.0;
    for session in &snapshot.sessions {
        if session.holder.session != lease.holder.session {
            continue;
        }
        if !session.gaps.is_empty() {
            return None;
        }
        seen = true;
        cores += f64::from(session.cores_10s);
    }
    seen.then_some(cores)
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{BoundProcess, GapCause, LeaseBinding, MeasurementGap, SessionUsage};

    use super::*;
    use crate::test_support::{active_lease, holder, profile, raw_process, session_usage};

    const SESSION: &str = "a";
    /// The holder runs as PID 1097 (see `holder`); its command's shell as PID 2000.
    const SHELL: u32 = 2_000;

    /// The provisional defaults: first check at 300 s, then every 120 s over a 120 s window,
    /// a 30% gap and a 25% margin.
    fn rule() -> ResizeRule {
        ResizeRule::from_config(&ResizeConfig::default()).unwrap()
    }

    /// An 8-core lease granted at 0 that may go down to 2 cores, with a command reported at
    /// 0 s whose shell started then.
    fn lease(id: i64) -> Lease {
        Lease {
            asked_cores: Some(8.0),
            min_cores: Some(2.0),
            bindings: vec![LeaseBinding {
                tool_use_id: format!("toolu_{id}"),
                bound_at_ms: 0,
                root: Some(BoundProcess {
                    pid: SHELL,
                    start_time: 0,
                }),
                guard: false,
                ended: false,
            }],
            ..active_lease(id, SESSION, profile(8.0, 4_096))
        }
    }

    /// The holder, plus the command's shell while it runs.
    fn table(shell_running: bool) -> ProcessTable {
        let session = holder(SESSION);
        let mut processes = vec![raw_process(session.pid, None, "claude.exe", 1)];
        if shell_running {
            processes.push(raw_process(SHELL, Some(session.pid), "bash.exe", 0));
        }
        ProcessTable::new(&processes)
    }

    fn sample(at_ms: i64, cores: f32) -> Snapshot {
        Snapshot {
            taken_at_ms: at_ms,
            sessions: vec![session_usage(SESSION, cores)],
            ..crate::test_support::snapshot(10.0, 8_192, None)
        }
    }

    /// No lease's memory is known.
    fn unmeasured(_: LeaseId) -> Option<LeaseMemory> {
        None
    }

    /// An 8-core lease granted at 0 with `cores` reserved: shrunk at its grant, or lowered.
    fn shrunk(id: i64, cores: f32) -> Lease {
        Lease {
            profile: profile(cores, 4_096),
            ..lease(id)
        }
    }

    /// Feeds one sample a second from `from_ms` up to `to_ms`, each with the cores `cores`
    /// gives for its time, and returns every proposal on the way with its time.
    fn run(
        watch: &mut ResizeWatch,
        leases: &[Lease],
        from_ms: i64,
        to_ms: i64,
        cores: impl Fn(i64) -> f32,
    ) -> Vec<(i64, Proposal)> {
        let table = table(true);
        let mut lowers = Vec::new();
        for at_ms in (from_ms..=to_ms).step_by(1_000) {
            let found = watch.observe(
                leases,
                &sample(at_ms, cores(at_ms)),
                &table,
                unmeasured,
                Some(&rule()),
            );
            lowers.extend(found.into_iter().map(|lower| (at_ms, lower)));
        }
        lowers
    }

    #[test]
    fn test_observe_lowers_a_settled_run_at_the_delay_to_its_mean_plus_the_margin() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        let lowers = run(&mut watch, &leases, 0, 299_000, |_| 2.6);
        assert!(lowers.is_empty(), "{lowers:?}");
        let lowers = run(&mut watch, &leases, 300_000, 300_000, |_| 2.6);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        let (at_ms, lower) = lowers[0];
        assert_eq!(
            (at_ms, lower.id, lower.to.ram_mb),
            (300_000, LeaseId(1), None)
        );
        // 2.6 x 1.25 = 3.25, rounded up to 3.5.
        assert_eq!(lower.to.cores, Some(3.5));
        assert!(
            (lower.measured.cores.unwrap() - 2.6).abs() < 1e-5,
            "{lower:?}"
        );
    }

    #[test]
    fn test_observe_keeps_a_run_whose_window_mean_stays_above_the_gap_line() {
        let mut watch = ResizeWatch::new();
        // The line is 8 x 0.7 = 5.6.
        let lowers = run(&mut watch, &[lease(1)], 0, 900_000, |_| 5.7);
        assert!(lowers.is_empty(), "{lowers:?}");
    }

    #[test]
    fn test_observe_keeps_a_run_when_one_average_in_the_window_crosses_the_line() {
        let mut watch = ResizeWatch::new();
        let peak = |at_ms| if at_ms == 250_000 { 6.0 } else { 1.0 };
        let lowers = run(&mut watch, &[lease(1)], 0, 300_000, peak);
        assert!(lowers.is_empty(), "{lowers:?}");
        // The next check, 120 s later, reads a window without the peak.
        let lowers = run(&mut watch, &[lease(1)], 301_000, 420_000, peak);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].0, 420_000);
        assert_eq!(lowers[0].1.to.cores, Some(2.0));
    }

    #[test]
    fn test_observe_never_lowers_below_min_cores() {
        let mut watch = ResizeWatch::new();
        let lowers = run(&mut watch, &[lease(1)], 0, 300_000, |_| 0.1);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].1.to.cores, Some(2.0));
        assert!((lowers[0].1.measured.cores.unwrap() - 0.1).abs() < 1e-6);
        let at_floor = Lease {
            profile: profile(2.0, 4_096),
            ..lease(2)
        };
        let lowers = run(&mut ResizeWatch::new(), &[at_floor], 0, 900_000, |_| 0.1);
        assert!(lowers.is_empty(), "{lowers:?}");
    }

    #[test]
    fn test_observe_never_lowers_a_benchmark_or_a_lease_without_a_minimum() {
        let benchmark = Lease {
            kind: LeaseKind::BenchmarkExclusive,
            ..lease(1)
        };
        let old = Lease {
            min_cores: None,
            ..lease(2)
        };
        for lease in [benchmark, old] {
            let lowers = run(&mut ResizeWatch::new(), &[lease], 0, 900_000, |_| 0.5);
            assert!(lowers.is_empty(), "{lowers:?}");
        }
    }

    #[test]
    fn test_observe_lowers_again_only_after_a_full_window_on_the_new_reservation() {
        let mut watch = ResizeWatch::new();
        let mut leases = [lease(1)];
        let lowers = run(&mut watch, &leases, 0, 300_000, |_| 4.0);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].1.to.cores, Some(5.0));
        leases[0].profile.cores = 5.0;
        // On 5 cores the line is 3.5: the same 4 cores stay put however long they run.
        let lowers = run(&mut watch, &leases, 301_000, 900_000, |_| 4.0);
        assert!(lowers.is_empty(), "{lowers:?}");
        // Once use drops, the next check after a full window at the new level lowers it.
        let lowers = run(&mut watch, &leases, 901_000, 1_100_000, |_| 2.0);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].0, 1_021_000);
        assert_eq!(lowers[0].1.to.cores, Some(2.5));
    }

    #[test]
    fn test_observe_starts_the_window_over_when_the_reservation_changes() {
        let mut watch = ResizeWatch::new();
        let mut leases = [lease(1)];
        run(&mut watch, &leases, 0, 250_000, |_| 1.0);
        leases[0].profile.cores = 7.0;
        // Due at 300 s, but the window on 7 cores is full only at 371 s.
        let lowers = run(&mut watch, &leases, 251_000, 400_000, |_| 1.0);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].0, 371_000);
    }

    #[test]
    fn test_observe_empties_the_window_on_a_measurement_gap() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        run(&mut watch, &leases, 0, 250_000, |_| 1.0);
        let gap = Snapshot {
            sessions: vec![SessionUsage {
                gaps: vec![MeasurementGap {
                    cause: GapCause::LeftJob,
                    pid: Some(4_120),
                    name: Some("pwsh.exe".into()),
                }],
                ..session_usage(SESSION, 1.0)
            }],
            ..sample(251_000, 1.0)
        };
        assert!(
            watch
                .observe(&leases, &gap, &table(true), unmeasured, Some(&rule()))
                .is_empty()
        );
        let lowers = run(&mut watch, &leases, 252_000, 400_000, |_| 1.0);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].0, 372_000);
    }

    #[test]
    fn test_observe_needs_a_running_bound_command() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        let ended = table(false);
        for at_ms in (0..=900_000).step_by(1_000) {
            let found = watch.observe(
                &leases,
                &sample(at_ms, 0.5),
                &ended,
                unmeasured,
                Some(&rule()),
            );
            assert!(found.is_empty(), "{found:?}");
        }
        let unbound = Lease {
            bindings: Vec::new(),
            ..lease(1)
        };
        let lowers = run(&mut ResizeWatch::new(), &[unbound], 0, 900_000, |_| 0.5);
        assert!(lowers.is_empty(), "{lowers:?}");
    }

    #[test]
    fn test_observe_never_lowers_while_the_session_holds_another_active_lease() {
        let mut watch = ResizeWatch::new();
        let second = Lease {
            bindings: Vec::new(),
            ..lease(2)
        };
        let both = [lease(1), second.clone()];
        let lowers = run(&mut watch, &both, 0, 900_000, |_| 0.5);
        assert!(lowers.is_empty(), "{lowers:?}");
        let queued = Lease {
            state: LeaseState::Queued,
            ..second
        };
        let lowers = run(&mut watch, &[lease(1), queued], 901_000, 1_100_000, |_| 0.5);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
    }

    #[test]
    fn test_observe_needs_the_session_in_the_sample() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        let table = table(true);
        for at_ms in (0..=900_000).step_by(1_000) {
            let unseen = Snapshot {
                sessions: vec![session_usage("other", 0.5)],
                ..sample(at_ms, 0.0)
            };
            assert!(
                watch
                    .observe(&leases, &unseen, &table, unmeasured, Some(&rule()))
                    .is_empty()
            );
        }
    }

    #[test]
    fn test_observe_off_forgets_every_window() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        run(&mut watch, &leases, 0, 299_000, |_| 1.0);
        let found = watch.observe(
            &leases,
            &sample(300_000, 1.0),
            &table(true),
            unmeasured,
            None,
        );
        assert!(found.is_empty());
        assert!(watch.windows.is_empty());
        let config = ResizeConfig {
            enabled: false,
            ..ResizeConfig::default()
        };
        assert_eq!(ResizeRule::from_config(&config), None);
    }

    #[test]
    fn test_observe_grows_a_shrunk_lease_at_the_delay_to_its_mean_plus_the_margin() {
        let mut watch = ResizeWatch::new();
        let leases = [shrunk(1, 4.0)];
        let found = run(&mut watch, &leases, 0, 299_000, |_| 5.0);
        assert!(found.is_empty(), "{found:?}");
        let found = run(&mut watch, &leases, 300_000, 300_000, |_| 5.0);
        assert_eq!(found.len(), 1, "{found:?}");
        let (at_ms, grow) = found[0];
        assert_eq!(
            (at_ms, grow.id, grow.to.ram_mb),
            (300_000, LeaseId(1), None)
        );
        // 5.0 x 1.25 = 6.25, rounded up to 6.5.
        assert_eq!(grow.to.cores, Some(6.5));
        assert!(
            (grow.measured.cores.unwrap() - 5.0).abs() < 1e-5,
            "{grow:?}"
        );
    }

    #[test]
    fn test_observe_grows_on_the_mean_even_when_some_averages_dip_below() {
        let mut watch = ResizeWatch::new();
        // 5 cores on a 4-core lease, with a link-phase dip to 1 core for 20 s of the window.
        let dips = |at_ms| {
            if (200_000..220_000).contains(&at_ms) {
                1.0
            } else {
                5.0
            }
        };
        let found = run(&mut watch, &[shrunk(1, 4.0)], 0, 300_000, dips);
        assert_eq!(found.len(), 1, "{found:?}");
        // The window holds 121 averages: (20 x 1 + 101 x 5) / 121 = 4.34, x 1.25 = 5.42.
        assert_eq!(found[0].1.to.cores, Some(5.5));
    }

    #[test]
    fn test_observe_grows_no_further_than_the_asked_cores() {
        let found = run(
            &mut ResizeWatch::new(),
            &[shrunk(1, 5.6)],
            0,
            300_000,
            |_| 7.5,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].1.to.cores, Some(8.0));
    }

    #[test]
    fn test_observe_never_grows_a_lease_granted_all_it_asked_for() {
        let found = run(&mut ResizeWatch::new(), &[lease(1)], 0, 900_000, |_| 11.0);
        assert!(found.is_empty(), "{found:?}");
        let benchmark = Lease {
            kind: LeaseKind::BenchmarkExclusive,
            ..shrunk(2, 4.0)
        };
        let found = run(&mut ResizeWatch::new(), &[benchmark], 0, 900_000, |_| 6.0);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn test_observe_keeps_a_lease_whose_mean_stays_at_its_reservation() {
        let found = run(
            &mut ResizeWatch::new(),
            &[shrunk(1, 4.0)],
            0,
            900_000,
            |_| 4.0,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn test_observe_grows_a_lowered_lease_back_after_a_full_window_on_its_new_size() {
        let mut watch = ResizeWatch::new();
        let mut leases = [lease(1)];
        let found = run(&mut watch, &leases, 0, 300_000, |_| 2.6);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].1.to.cores, Some(3.5));
        leases[0].profile.cores = 3.5;
        // The run picks up at 301 s; the window on 3.5 cores is full at 421 s, when the check
        // due at 420 s runs.
        let found = run(&mut watch, &leases, 301_000, 500_000, |_| 6.0);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, 421_000);
        assert_eq!(found[0].1.to.cores, Some(7.5));
    }

    #[test]
    fn test_observe_never_grows_while_the_measurement_is_incomplete() {
        let ended = table(false);
        let mut watch = ResizeWatch::new();
        let leases = [shrunk(1, 4.0)];
        for at_ms in (0..=900_000).step_by(1_000) {
            let found = watch.observe(
                &leases,
                &sample(at_ms, 6.0),
                &ended,
                unmeasured,
                Some(&rule()),
            );
            assert!(found.is_empty(), "{found:?}");
        }
        let second = Lease {
            bindings: Vec::new(),
            ..lease(2)
        };
        let found = run(
            &mut ResizeWatch::new(),
            &[shrunk(1, 4.0), second],
            0,
            900_000,
            |_| 6.0,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn test_observe_never_resizes_a_held_lease_either_way() {
        let held = |lease: Lease| Lease {
            resize_hold: Some(ResizeHold::Held),
            ..lease
        };
        let lowers = run(
            &mut ResizeWatch::new(),
            &[held(lease(1))],
            0,
            900_000,
            |_| 1.0,
        );
        assert!(lowers.is_empty(), "{lowers:?}");
        let grows = run(
            &mut ResizeWatch::new(),
            &[held(shrunk(2, 3.0))],
            0,
            900_000,
            |_| 5.0,
        );
        assert!(grows.is_empty(), "{grows:?}");
    }

    #[test]
    fn test_observe_never_lowers_a_pinned_lease_but_grows_it_back_to_the_pin() {
        let pinned = |lease: Lease| Lease {
            resize_hold: Some(ResizeHold::Pinned),
            ..lease
        };
        let lowers = run(
            &mut ResizeWatch::new(),
            &[pinned(lease(1))],
            0,
            900_000,
            |_| 1.0,
        );
        assert!(lowers.is_empty(), "{lowers:?}");
        let grows = run(
            &mut ResizeWatch::new(),
            &[pinned(shrunk(2, 3.0))],
            0,
            300_000,
            |_| 9.0,
        );
        assert_eq!(grows.len(), 1, "{grows:?}");
        assert_eq!(grows[0].1.to.cores, Some(8.0));
    }

    /// A lease that asked for 8,192 MB and was granted 4,096, measured at the 4 of its 8 cores
    /// that keep them as they are.
    fn ram_shrunk(id: i64) -> Lease {
        Lease {
            asked_ram_mb: Some(8_192),
            ..lease(id)
        }
    }

    fn held(current_mb: u64, peak_mb: u64) -> LeaseMemory {
        LeaseMemory {
            current_mb,
            peak_mb,
            complete: true,
            whole_session: false,
        }
    }

    /// Feeds one sample a second from `from_ms` up to `to_ms` while `leases` run at 6 of 8
    /// cores, each holding what `memory` gives for the time, and returns the RAM sizes proposed
    /// with their times and the peaks that decided them.
    fn run_ram(
        watch: &mut ResizeWatch,
        leases: &[Lease],
        rule: &ResizeRule,
        from_ms: i64,
        to_ms: i64,
        memory: impl Fn(i64) -> LeaseMemory,
    ) -> Vec<(i64, u64, u64)> {
        let table = table(true);
        let mut grows = Vec::new();
        for at_ms in (from_ms..=to_ms).step_by(1_000) {
            let found = watch.observe(
                leases,
                &sample(at_ms, 6.0),
                &table,
                |_| Some(memory(at_ms)),
                Some(rule),
            );
            for proposal in found {
                assert_eq!((proposal.to.cores, proposal.measured.cores), (None, None));
                grows.push((
                    at_ms,
                    proposal.to.ram_mb.unwrap(),
                    proposal.measured.ram_mb.unwrap(),
                ));
            }
        }
        grows
    }

    #[test]
    fn test_observe_grows_ram_at_the_delay_to_the_windows_peak_plus_the_margin() {
        let mut watch = ResizeWatch::new();
        // Mostly under the reservation: the peak decides, not the mean.
        let memory = |at_ms| match at_ms {
            250_000 => held(5_000, 5_000),
            _ => held(3_000, 5_000),
        };
        let grows = run_ram(&mut watch, &[ram_shrunk(1)], &rule(), 0, 300_000, memory);
        // 5,000 x 1.25 = 6,250, rounded up to 25 steps of 256.
        assert_eq!(grows, [(300_000, 6_400, 5_000)]);
    }

    #[test]
    fn test_observe_counts_a_peak_that_rose_between_two_samples() {
        let mut watch = ResizeWatch::new();
        let memory = |at_ms| held(3_000, if at_ms < 250_000 { 3_000 } else { 5_000 });
        let grows = run_ram(&mut watch, &[ram_shrunk(1)], &rule(), 0, 300_000, memory);
        assert_eq!(grows, [(300_000, 6_400, 5_000)]);
    }

    #[test]
    fn test_observe_leaves_out_a_ram_peak_from_before_the_window() {
        let memory = |at_ms| match at_ms {
            60_000 => held(5_000, 5_000),
            _ => held(3_000, if at_ms < 60_000 { 3_000 } else { 5_000 }),
        };
        let leases = [ram_shrunk(1)];
        let grows = run_ram(
            &mut ResizeWatch::new(),
            &leases,
            &rule(),
            0,
            900_000,
            memory,
        );
        assert_eq!(grows, []);
        // The same when the watch first sees the lease after its peak.
        let mut late = ResizeWatch::new();
        let grows = run_ram(&mut late, &leases, &rule(), 61_000, 900_000, memory);
        assert_eq!(grows, []);
    }

    #[test]
    fn test_observe_grows_ram_no_further_than_asked_and_never_a_lease_that_has_it() {
        let huge = |_| held(66_000, 66_000);
        let mut watch = ResizeWatch::new();
        let grows = run_ram(&mut watch, &[ram_shrunk(1)], &rule(), 0, 300_000, huge);
        assert_eq!(grows, [(300_000, 8_192, 66_000)]);
        let mut watch = ResizeWatch::new();
        let grows = run_ram(&mut watch, &[lease(1)], &rule(), 0, 900_000, huge);
        assert_eq!(grows, []);
    }

    #[test]
    fn test_observe_keeps_ram_that_stays_at_its_reservation() {
        let exact = |_| held(4_096, 4_096);
        let mut watch = ResizeWatch::new();
        let grows = run_ram(&mut watch, &[ram_shrunk(1)], &rule(), 0, 900_000, exact);
        assert_eq!(grows, []);
    }

    #[test]
    fn test_observe_grows_ram_on_incomplete_and_whole_session_figures() {
        let doubted = |_| LeaseMemory {
            complete: false,
            ..held(5_000, 5_000)
        };
        let session = |_| LeaseMemory {
            complete: false,
            whole_session: true,
            ..held(5_000, 5_000)
        };
        let leases = [ram_shrunk(1)];
        let grows = run_ram(
            &mut ResizeWatch::new(),
            &leases,
            &rule(),
            0,
            300_000,
            doubted,
        );
        assert_eq!(grows, [(300_000, 6_400, 5_000)]);
        let grows = run_ram(
            &mut ResizeWatch::new(),
            &leases,
            &rule(),
            0,
            300_000,
            session,
        );
        assert_eq!(grows, [(300_000, 6_400, 5_000)]);
    }

    #[test]
    fn test_observe_never_grows_ram_on_what_another_lease_of_the_session_held() {
        let mut watch = ResizeWatch::new();
        let second = Lease {
            bindings: Vec::new(),
            ..lease(2)
        };
        // Lease 2's command takes 9,000 MB, which lease 1's figures include and whose peak
        // they keep after lease 2 ended.
        let memory = |at_ms| match at_ms {
            200_000..400_000 => held(9_000, 9_000),
            400_000.. => held(3_000, 9_000),
            _ => held(3_000, 3_000),
        };
        let alone = [ram_shrunk(1)];
        let both = [ram_shrunk(1), second];
        for (leases, from_ms, to_ms) in [
            (&alone[..], 0, 199_000),
            (&both[..], 200_000, 400_000),
            (&alone[..], 401_000, 900_000),
        ] {
            let grows = run_ram(&mut watch, leases, &rule(), from_ms, to_ms, memory);
            assert_eq!(grows, []);
        }
    }

    #[test]
    fn test_observe_never_grows_ram_while_held_or_switched_off_but_grows_a_pinned_lease() {
        let memory = |_| held(5_000, 5_000);
        let with_hold = |resize_hold| Lease {
            resize_hold: Some(resize_hold),
            ..ram_shrunk(1)
        };
        let grows = |lease: Lease, rule: &ResizeRule| {
            run_ram(&mut ResizeWatch::new(), &[lease], rule, 0, 300_000, memory)
        };
        assert_eq!(grows(with_hold(ResizeHold::Held), &rule()), []);
        assert_eq!(grows(with_hold(ResizeHold::Pinned), &rule()).len(), 1);
        let off = ResizeConfig {
            ram_enabled: false,
            ..ResizeConfig::default()
        };
        let off = ResizeRule::from_config(&off).unwrap();
        assert_eq!(grows(ram_shrunk(1), &off), []);
    }

    #[test]
    fn test_observe_proposes_fewer_cores_and_more_ram_at_once() {
        let mut watch = ResizeWatch::new();
        let table = table(true);
        let mut found = Vec::new();
        for at_ms in (0..=300_000).step_by(1_000) {
            found.extend(watch.observe(
                &[ram_shrunk(1)],
                &sample(at_ms, 2.0),
                &table,
                |_| Some(held(5_000, 5_000)),
                Some(&rule()),
            ));
        }
        assert_eq!(found.len(), 1, "{found:?}");
        let both = Size {
            cores: Some(2.5),
            ram_mb: Some(6_400),
        };
        assert_eq!(found[0].to, both);
        assert_eq!(found[0].measured.ram_mb, Some(5_000));
    }

    #[test]
    fn test_round_up_to_step_keeps_exact_steps() {
        assert_eq!(round_up_to_step(2.5), 2.5);
        assert_eq!(round_up_to_step(2.500_000_1), 2.5);
        assert_eq!(round_up_to_step(2.51), 3.0);
        assert_eq!(round_up_to_step(0.0), 0.0);
    }
}
