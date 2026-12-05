//! Noticing heavy work a session runs with no active lease.
//!
//! The PreToolUse hook denies only what the classifier calls heavy, so a script it does not
//! recognise runs unleased, and a script's later launches outlive the lease they started under.
//! allotd cannot stop either in time; it tells the session afterwards through a notice.

use std::{collections::HashMap, time::Duration};

use allot_shared::{
    types::{Lease, LeaseState, SessionKey, SessionUsage, Snapshot},
    ui::{JobProcess, UnleasedLoad},
};

/// When a session counts as running heavy work with no lease.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnleasedRule {
    /// The session's 10-second average must stay at or above this many cores.
    pub cores: f32,
    /// For this long, with no active lease. It also sets how long the session must stay below
    /// `cores` before it can be told again. Zero turns the watch off.
    pub hold: Duration,
}

impl UnleasedRule {
    fn is_off(&self) -> bool {
        self.cores <= 0.0 || self.hold.is_zero()
    }
}

/// A session to tell about the heavy work it ran with no lease.
#[derive(Debug, Clone, PartialEq)]
pub struct Raised {
    /// The session.
    pub session: SessionKey,
    /// What it ran.
    pub load: UnleasedLoad,
}

/// Where each session stands, between samples.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Episode {
    /// Busy with no active lease since `since_ms`, with the sum and count of the loads seen.
    Busy {
        since_ms: i64,
        cores_sum: f64,
        samples: u32,
    },
    /// Already told; below the threshold since `quiet_since_ms`, or still busy.
    Told { quiet_since_ms: Option<i64> },
}

/// Which sessions have been busy with no active lease, and since when.
#[derive(Debug, Clone, Default)]
pub struct UnleasedWatch {
    episodes: HashMap<SessionKey, Episode>,
}

impl UnleasedWatch {
    /// An empty watch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one sample and returns the sessions to tell now, each once per episode.
    ///
    /// A session holding an active lease is never told and starts over, so the hold time of
    /// a session whose lease just ended counts from the first sample after the end. A queued
    /// lease does not count: the work runs now, before the lease starts. Any sample below
    /// the threshold before the hold time ends starts the wait over. After a notice, the
    /// session must stay below the threshold for the hold time before it can be told again.
    pub fn observe(
        &mut self,
        leases: &[Lease],
        snapshot: &Snapshot,
        rule: &UnleasedRule,
    ) -> Vec<Raised> {
        if rule.is_off() {
            self.episodes.clear();
            return Vec::new();
        }
        let now_ms = snapshot.taken_at_ms;
        let hold_ms = i64::try_from(rule.hold.as_millis()).unwrap_or(i64::MAX);
        let previous = std::mem::take(&mut self.episodes);
        let mut raised = Vec::new();
        for usage in &snapshot.sessions {
            let session = &usage.holder.session;
            if holds_active_lease(leases, session) {
                continue;
            }
            let busy = usage.cores_10s >= rule.cores;
            let next = match (previous.get(session).copied(), busy) {
                (None, false) => None,
                (None, true) => Some(Episode::Busy {
                    since_ms: now_ms,
                    cores_sum: f64::from(usage.cores_10s),
                    samples: 1,
                }),
                (Some(Episode::Busy { .. }), false) => None,
                (
                    Some(Episode::Busy {
                        since_ms,
                        cores_sum,
                        samples,
                    }),
                    true,
                ) => {
                    let cores_sum = cores_sum + f64::from(usage.cores_10s);
                    let samples = samples + 1;
                    if now_ms.saturating_sub(since_ms) >= hold_ms {
                        raised.push(Raised {
                            session: session.clone(),
                            load: UnleasedLoad {
                                since_ms,
                                // An average of f32 loads fits back into an f32.
                                #[allow(clippy::cast_possible_truncation)]
                                cores: (cores_sum / f64::from(samples)) as f32,
                                busiest: busiest(usage),
                            },
                        });
                        Some(Episode::Told {
                            quiet_since_ms: None,
                        })
                    } else {
                        Some(Episode::Busy {
                            since_ms,
                            cores_sum,
                            samples,
                        })
                    }
                }
                (Some(Episode::Told { .. }), true) => Some(Episode::Told {
                    quiet_since_ms: None,
                }),
                (Some(Episode::Told { quiet_since_ms }), false) => {
                    let quiet_since_ms = quiet_since_ms.unwrap_or(now_ms);
                    (now_ms.saturating_sub(quiet_since_ms) < hold_ms).then_some(Episode::Told {
                        quiet_since_ms: Some(quiet_since_ms),
                    })
                }
            };
            if let Some(episode) = next {
                self.episodes.insert(session.clone(), episode);
            }
        }
        raised
    }

    /// The sessions told in their ongoing episode: still busy, or not yet quiet for the hold
    /// time, and holding no active lease.
    pub fn told(&self) -> impl Iterator<Item = &SessionKey> {
        self.episodes
            .iter()
            .filter(|(_, episode)| matches!(episode, Episode::Told { .. }))
            .map(|(session, _)| session)
    }
}

fn holds_active_lease(leases: &[Lease], session: &SessionKey) -> bool {
    leases
        .iter()
        .any(|lease| lease.state == LeaseState::Active && &lease.holder.session == session)
}

/// The session's busiest process, which names the work for the session.
fn busiest(usage: &SessionUsage) -> Option<JobProcess> {
    usage.processes.first().map(|process| JobProcess {
        pid: process.pid,
        name: process.name.clone(),
        exe: process.exe.clone(),
        bound: false,
    })
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{LeaseKind, ProcessUsage, ResourceUsage};

    use super::*;
    use crate::test_support::{active_lease, profile, queued_lease, session_usage};

    const SESSION: &str = "a";
    const RULE: UnleasedRule = UnleasedRule {
        cores: 2.0,
        hold: Duration::from_secs(60),
    };

    fn sample(at_ms: i64, cores: f32) -> Snapshot {
        let mut usage = session_usage(SESSION, cores);
        usage.processes = vec![ProcessUsage {
            pid: 4_120,
            name: "python.exe".into(),
            exe: None,
            usage: ResourceUsage {
                cores,
                ..ResourceUsage::default()
            },
        }];
        Snapshot {
            taken_at_ms: at_ms,
            sessions: vec![usage],
            ..crate::test_support::snapshot(10.0, 8_192, None)
        }
    }

    /// Feeds one sample a second from `from_ms` up to `to_ms` and returns every session told.
    fn run(
        watch: &mut UnleasedWatch,
        leases: &[Lease],
        from_ms: i64,
        to_ms: i64,
        cores: f32,
    ) -> Vec<Raised> {
        (from_ms..=to_ms)
            .step_by(1_000)
            .flat_map(|at_ms| watch.observe(leases, &sample(at_ms, cores), &RULE))
            .collect()
    }

    #[test]
    fn test_busy_session_without_a_lease_is_told_once_after_the_hold() {
        let mut watch = UnleasedWatch::new();
        assert!(run(&mut watch, &[], 0, 59_000, 3.0).is_empty());
        let raised = run(&mut watch, &[], 60_000, 60_000, 5.0);
        assert_eq!(raised.len(), 1);
        assert_eq!(raised[0].session, SessionKey(SESSION.into()));
        let load = &raised[0].load;
        assert_eq!(load.since_ms, 0);
        assert!((load.cores - 185.0 / 61.0).abs() < 1e-4, "{}", load.cores);
        assert_eq!(
            load.busiest,
            Some(JobProcess {
                pid: 4_120,
                name: "python.exe".into(),
                exe: None,
                bound: false,
            })
        );
        assert!(run(&mut watch, &[], 61_000, 600_000, 3.0).is_empty());
    }

    fn told(watch: &UnleasedWatch) -> Vec<SessionKey> {
        watch.told().cloned().collect()
    }

    #[test]
    fn test_told_session_stays_told_until_quiet_for_the_hold() {
        let mut watch = UnleasedWatch::new();
        run(&mut watch, &[], 0, 59_000, 3.0);
        assert!(told(&watch).is_empty(), "busy but not yet told");
        run(&mut watch, &[], 60_000, 60_000, 3.0);
        assert_eq!(told(&watch), [SessionKey(SESSION.into())]);
        run(&mut watch, &[], 61_000, 120_000, 0.5);
        assert_eq!(
            told(&watch),
            [SessionKey(SESSION.into())],
            "quiet for less than the hold"
        );
        run(&mut watch, &[], 121_000, 121_000, 0.5);
        assert!(told(&watch).is_empty());
    }

    #[test]
    fn test_told_session_that_takes_a_lease_is_no_longer_told() {
        let mut watch = UnleasedWatch::new();
        run(&mut watch, &[], 0, 60_000, 3.0);
        let leased = [active_lease(1, SESSION, profile(4.0, 1_024))];
        run(&mut watch, &leased, 61_000, 61_000, 3.0);
        assert!(told(&watch).is_empty());
    }

    #[test]
    fn test_light_session_is_never_told() {
        let mut watch = UnleasedWatch::new();
        assert!(run(&mut watch, &[], 0, 600_000, 1.9).is_empty());
    }

    #[test]
    fn test_dip_below_the_threshold_starts_the_hold_over() {
        let mut watch = UnleasedWatch::new();
        run(&mut watch, &[], 0, 50_000, 3.0);
        run(&mut watch, &[], 51_000, 51_000, 0.5);
        assert!(run(&mut watch, &[], 52_000, 111_000, 3.0).is_empty());
        assert_eq!(run(&mut watch, &[], 112_000, 112_000, 3.0).len(), 1);
    }

    #[test]
    fn test_session_is_told_again_only_after_staying_quiet_for_the_hold() {
        let mut watch = UnleasedWatch::new();
        assert_eq!(run(&mut watch, &[], 0, 60_000, 3.0).len(), 1);
        run(&mut watch, &[], 61_000, 100_000, 0.5);
        assert!(run(&mut watch, &[], 101_000, 300_000, 3.0).is_empty());
        run(&mut watch, &[], 301_000, 361_000, 0.5);
        let again = run(&mut watch, &[], 362_000, 422_000, 3.0);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].load.since_ms, 362_000);
    }

    #[test]
    fn test_active_lease_suppresses_and_the_hold_restarts_after_it_ends() {
        let mut watch = UnleasedWatch::new();
        let leased = [active_lease(1, SESSION, profile(4.0, 1_024))];
        assert!(run(&mut watch, &leased, 0, 600_000, 3.0).is_empty());
        assert!(run(&mut watch, &[], 601_000, 660_000, 3.0).is_empty());
        let raised = run(&mut watch, &[], 661_000, 661_000, 3.0);
        assert_eq!(raised.len(), 1);
        assert_eq!(raised[0].load.since_ms, 601_000);
    }

    #[test]
    fn test_lease_taken_after_a_notice_lets_the_session_be_told_again() {
        let mut watch = UnleasedWatch::new();
        assert_eq!(run(&mut watch, &[], 0, 60_000, 3.0).len(), 1);
        let leased = [active_lease(1, SESSION, profile(4.0, 1_024))];
        run(&mut watch, &leased, 61_000, 90_000, 3.0);
        assert_eq!(run(&mut watch, &[], 91_000, 151_000, 3.0).len(), 1);
    }

    #[test]
    fn test_queued_lease_does_not_suppress() {
        let mut watch = UnleasedWatch::new();
        let queued = [queued_lease(
            1,
            SESSION,
            profile(4.0, 1_024),
            LeaseKind::BenchmarkExclusive,
            0,
        )];
        assert_eq!(run(&mut watch, &queued, 0, 60_000, 3.0).len(), 1);
    }

    #[test]
    fn test_another_sessions_lease_does_not_suppress() {
        let mut watch = UnleasedWatch::new();
        let other = [active_lease(1, "b", profile(4.0, 1_024))];
        assert_eq!(run(&mut watch, &other, 0, 60_000, 3.0).len(), 1);
    }

    #[test]
    fn test_off_rule_tells_nothing_and_forgets_the_episodes() {
        let mut watch = UnleasedWatch::new();
        run(&mut watch, &[], 0, 50_000, 3.0);
        let off = UnleasedRule {
            hold: Duration::ZERO,
            ..RULE
        };
        assert!(watch.observe(&[], &sample(51_000, 3.0), &off).is_empty());
        assert!(run(&mut watch, &[], 52_000, 111_000, 3.0).is_empty());
    }

    #[test]
    fn test_session_gone_from_the_sample_is_forgotten() {
        let mut watch = UnleasedWatch::new();
        run(&mut watch, &[], 0, 50_000, 3.0);
        let empty = Snapshot {
            taken_at_ms: 51_000,
            ..crate::test_support::snapshot(10.0, 8_192, None)
        };
        assert!(watch.observe(&[], &empty, &RULE).is_empty());
        assert!(run(&mut watch, &[], 52_000, 111_000, 3.0).is_empty());
    }
}
