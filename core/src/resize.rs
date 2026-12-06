//! Lowering a running lease to what it measures, so a long run that settles below its
//! reservation gives the room back while it still runs.
//!
//! Each normal lease keeps a window of its session's 10 s averages. A check is due
//! [`ResizeRule::delay_ms`] after the grant and every [`ResizeRule::interval_ms`] after the
//! last check. It reads a full window and lowers the lease when the window's mean and every
//! average in it stay below the reservation less the gap; the lease goes to the mean plus the
//! margin, rounded up to half a core, never below its `min_cores`. The gap and the rounding
//! keep a lowered lease from being lowered again by the next window's noise.
//!
//! Only what is measured completely is lowered. A sample is incomplete while the session holds
//! another active lease, no bound command of the lease runs, or the session has a measurement
//! gap, and an incomplete sample empties the window. Benchmarks are never lowered, nor leases
//! from before minimums were recorded.

use std::{collections::VecDeque, time::Duration};

use allot_shared::{
    config::ResizeConfig,
    types::{Lease, LeaseId, LeaseKind, LeaseState, Snapshot},
};

use crate::{binding, process::ProcessTable};

/// Lowered cores are rounded up to a multiple of this.
pub const RESIZE_STEP_CORES: f32 = 0.5;

// Keeps a mean that is a multiple of the step from rounding up to the next one.
const EPSILON: f64 = 1e-6;

/// When and how far a lease is lowered, from the `[resize]` config, with times in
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
        })
    }

    /// The cores a lease reserving `reserved` with a floor of `min_cores` is lowered to after
    /// a window of `samples`, and their mean; `None` when it keeps its reservation.
    fn lowered(
        &self,
        samples: &VecDeque<Sample>,
        reserved: f32,
        min_cores: f32,
    ) -> Option<(f32, f32)> {
        if samples.is_empty() {
            return None;
        }
        let line = f64::from(reserved) * (1.0 - self.gap);
        let mean = samples.iter().map(|sample| sample.cores).sum::<f64>() / samples.len() as f64;
        if mean >= line || samples.iter().any(|sample| sample.cores >= line) {
            return None;
        }
        let to_cores = round_up_to_step(mean * (1.0 + self.margin)).max(min_cores);
        (f64::from(to_cores) < f64::from(reserved) - EPSILON).then_some((to_cores, mean as f32))
    }
}

fn millis(secs: u64) -> i64 {
    i64::try_from(Duration::from_secs(secs).as_millis()).unwrap_or(i64::MAX)
}

fn round_up_to_step(cores: f64) -> f32 {
    let step = f64::from(RESIZE_STEP_CORES);
    (((cores / step) - EPSILON).ceil().max(0.0) * step) as f32
}

/// A lease the watch found to lower.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lower {
    /// The lease.
    pub id: LeaseId,
    /// The cores to lower it to.
    pub to_cores: f32,
    /// The mean of the window that decided it, in cores.
    pub measured_cores: f32,
}

/// The windows of the active leases that may be lowered.
#[derive(Debug, Clone, Default)]
pub struct ResizeWatch {
    windows: Vec<Window>,
}

#[derive(Debug, Clone)]
struct Window {
    id: LeaseId,
    /// The reservation the samples were taken against; a change starts the window over.
    reserved: f32,
    /// When the current run of complete samples began.
    since_ms: Option<i64>,
    samples: VecDeque<Sample>,
    next_check_ms: i64,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at_ms: i64,
    cores: f64,
}

impl ResizeWatch {
    /// An empty watch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one sample and returns the leases to lower now. A `None` rule turns the watch
    /// off and forgets every window.
    ///
    /// A lease returned but not lowered is checked again one interval later.
    pub fn observe(
        &mut self,
        leases: &[Lease],
        snapshot: &Snapshot,
        table: &ProcessTable,
        rule: Option<&ResizeRule>,
    ) -> Vec<Lower> {
        let mut previous = std::mem::take(&mut self.windows);
        let Some(rule) = rule else {
            return Vec::new();
        };
        let now_ms = snapshot.taken_at_ms;
        let mut lowers = Vec::new();
        for lease in leases.iter().filter(|lease| is_lowerable(lease)) {
            let (Some(granted_ms), Some(min_cores)) = (lease.granted_at_ms, lease.min_cores) else {
                continue;
            };
            let reserved = lease.profile.cores;
            let mut window = match previous.iter().position(|window| window.id == lease.id) {
                Some(at) => previous.swap_remove(at),
                None => Window {
                    id: lease.id,
                    reserved,
                    since_ms: None,
                    samples: VecDeque::new(),
                    next_check_ms: granted_ms.saturating_add(rule.delay_ms),
                },
            };
            if window.reserved.to_bits() != reserved.to_bits() {
                window.reserved = reserved;
                window.forget();
            }
            match measured_cores(lease, leases, snapshot, table) {
                Some(cores) => window.push(now_ms, cores, rule.window_ms),
                None => window.forget(),
            }
            let full = window
                .since_ms
                .is_some_and(|since| now_ms.saturating_sub(since) >= rule.window_ms);
            if full && now_ms >= window.next_check_ms {
                window.next_check_ms = now_ms.saturating_add(rule.interval_ms);
                if let Some((to_cores, measured_cores)) =
                    rule.lowered(&window.samples, reserved, min_cores)
                {
                    lowers.push(Lower {
                        id: lease.id,
                        to_cores,
                        measured_cores,
                    });
                }
            }
            self.windows.push(window);
        }
        lowers
    }
}

impl Window {
    fn push(&mut self, at_ms: i64, cores: f64, window_ms: i64) {
        self.since_ms.get_or_insert(at_ms);
        self.samples.push_back(Sample { at_ms, cores });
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

/// Whether `lease` is one resize may lower: an active normal lease. One with no recorded
/// minimum is skipped too, as it never shrinks at its grant.
fn is_lowerable(lease: &Lease) -> bool {
    lease.state == LeaseState::Active && lease.kind == LeaseKind::Normal
}

/// The 10 s average of `lease`'s session when the sample measures it completely, else `None`:
/// the session holds no other active lease, a command bound to the lease runs, and the sample
/// shows the session with no measurement gap.
fn measured_cores(
    lease: &Lease,
    leases: &[Lease],
    snapshot: &Snapshot,
    table: &ProcessTable,
) -> Option<f64> {
    let shared = leases.iter().any(|other| {
        other.id != lease.id
            && other.state == LeaseState::Active
            && other.holder.session == lease.holder.session
    });
    if shared || !binding::command_runs(lease, leases, table, snapshot.taken_at_ms) {
        return None;
    }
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
            min_cores: Some(2.0),
            bindings: vec![LeaseBinding {
                tool_use_id: format!("toolu_{id}"),
                bound_at_ms: 0,
                root: Some(BoundProcess {
                    pid: SHELL,
                    start_time: 0,
                }),
                guard: false,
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

    /// Feeds one sample a second from `from_ms` up to `to_ms`, each with the cores `cores`
    /// gives for its time, and returns every lowering on the way with its time.
    fn run(
        watch: &mut ResizeWatch,
        leases: &[Lease],
        from_ms: i64,
        to_ms: i64,
        cores: impl Fn(i64) -> f32,
    ) -> Vec<(i64, Lower)> {
        let table = table(true);
        let mut lowers = Vec::new();
        for at_ms in (from_ms..=to_ms).step_by(1_000) {
            let found = watch.observe(leases, &sample(at_ms, cores(at_ms)), &table, Some(&rule()));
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
        assert_eq!((at_ms, lower.id), (300_000, LeaseId(1)));
        // 2.6 x 1.25 = 3.25, rounded up to 3.5.
        assert_eq!(lower.to_cores, 3.5);
        assert!((lower.measured_cores - 2.6).abs() < 1e-5, "{lower:?}");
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
        assert_eq!(lowers[0].1.to_cores, 2.0);
    }

    #[test]
    fn test_observe_never_lowers_below_min_cores() {
        let mut watch = ResizeWatch::new();
        let lowers = run(&mut watch, &[lease(1)], 0, 300_000, |_| 0.1);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].1.to_cores, 2.0);
        assert!((lowers[0].1.measured_cores - 0.1).abs() < 1e-6);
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
        assert_eq!(lowers[0].1.to_cores, 5.0);
        leases[0].profile.cores = 5.0;
        // On 5 cores the line is 3.5: the same 4 cores stay put however long they run.
        let lowers = run(&mut watch, &leases, 301_000, 900_000, |_| 4.0);
        assert!(lowers.is_empty(), "{lowers:?}");
        // Once use drops, the next check after a full window at the new level lowers it.
        let lowers = run(&mut watch, &leases, 901_000, 1_100_000, |_| 2.0);
        assert_eq!(lowers.len(), 1, "{lowers:?}");
        assert_eq!(lowers[0].0, 1_021_000);
        assert_eq!(lowers[0].1.to_cores, 2.5);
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
                .observe(&leases, &gap, &table(true), Some(&rule()))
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
            let found = watch.observe(&leases, &sample(at_ms, 0.5), &ended, Some(&rule()));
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
                    .observe(&leases, &unseen, &table, Some(&rule()))
                    .is_empty()
            );
        }
    }

    #[test]
    fn test_observe_off_forgets_every_window() {
        let mut watch = ResizeWatch::new();
        let leases = [lease(1)];
        run(&mut watch, &leases, 0, 299_000, |_| 1.0);
        let found = watch.observe(&leases, &sample(300_000, 1.0), &table(true), None);
        assert!(found.is_empty());
        assert!(watch.windows.is_empty());
        let config = ResizeConfig {
            enabled: false,
            ..ResizeConfig::default()
        };
        assert_eq!(ResizeRule::from_config(&config), None);
    }

    #[test]
    fn test_round_up_to_step_keeps_exact_steps() {
        assert_eq!(round_up_to_step(2.5), 2.5);
        assert_eq!(round_up_to_step(2.500_000_1), 2.5);
        assert_eq!(round_up_to_step(2.51), 3.0);
        assert_eq!(round_up_to_step(0.0), 0.0);
    }
}
