//! Each active lease's memory while it runs: what it holds now, the most it held, and whether
//! that peak is the whole one.
//!
//! A RAM resize may lower a lease only on a whole peak, and a peak that reads low is the
//! dangerous error, so anything that may have gone unmeasured marks the peak incomplete for the
//! rest of the run. A lease with no job or cgroup of its own, as on macOS, follows its session's
//! RAM, which is never a whole peak.

use std::collections::HashMap;

use allot_shared::types::{Lease, LeaseId, LeaseMemory, LeaseState, SessionUsage};

/// One reading of the job or cgroup that holds a lease's processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseReading {
    /// What it holds now, in MB.
    pub current_mb: u64,
    /// The most it held, since the grant or since the previous reading, in MB.
    pub peak_mb: u64,
    /// Whether something may have gone unmeasured since the previous reading.
    pub incomplete: bool,
}

/// The memory of every active lease, across samples.
#[derive(Debug, Default)]
pub struct LeaseMemories {
    leases: HashMap<LeaseId, Tracked>,
}

#[derive(Debug, Default)]
struct Tracked {
    figures: Option<Figures>,
    /// Set once something may have gone unmeasured; never cleared.
    doubted: bool,
}

#[derive(Debug, Clone, Copy)]
struct Figures {
    current_mb: u64,
    peak_mb: u64,
    /// Whether they are the lease's own, not its session's.
    own: bool,
}

impl LeaseMemories {
    /// Folds one sample in: each active lease of `leases` takes its own reading from
    /// `readings`, or the RAM of its session in `sessions` while it has never had one, and the
    /// leases no longer active are forgotten. A session with a measurement gap leaves the
    /// peaks of its leases incomplete.
    pub fn sample(
        &mut self,
        leases: &[Lease],
        sessions: &[SessionUsage],
        readings: &[(LeaseId, LeaseReading)],
    ) {
        let active: Vec<&Lease> = leases
            .iter()
            .filter(|lease| lease.state == LeaseState::Active)
            .collect();
        self.leases
            .retain(|id, _| active.iter().any(|lease| lease.id == *id));
        for lease in active {
            let session = sessions
                .iter()
                .find(|usage| usage.holder.session == lease.holder.session);
            let tracked = self.leases.entry(lease.id).or_default();
            tracked.doubted |= session.is_some_and(|usage| !usage.gaps.is_empty());
            match readings.iter().find(|(id, _)| *id == lease.id) {
                Some((_, reading)) => tracked.read(*reading),
                // Its own job or cgroup was read before and no longer is.
                None if tracked.figures.is_some_and(|figures| figures.own) => {
                    tracked.doubted = true;
                }
                None => {
                    if let Some(session) = session {
                        tracked.read_session(session.usage.ram_mb);
                    }
                }
            }
        }
    }

    /// Adds a reading of lease `id` taken between two samples, such as its last one.
    pub fn read(&mut self, id: LeaseId, reading: LeaseReading) {
        self.leases.entry(id).or_default().read(reading);
    }

    /// Marks the peak of lease `id` incomplete for the rest of its run.
    pub fn doubt(&mut self, id: LeaseId) {
        self.leases.entry(id).or_default().doubted = true;
    }

    /// The memory of lease `id`; `None` before anything was measured.
    pub fn get(&self, id: LeaseId) -> Option<LeaseMemory> {
        self.leases.get(&id).and_then(Tracked::memory)
    }

    /// [`LeaseMemories::get`], forgetting the lease.
    pub fn take(&mut self, id: LeaseId) -> Option<LeaseMemory> {
        self.leases.remove(&id).and_then(|tracked| tracked.memory())
    }
}

impl Tracked {
    fn read(&mut self, reading: LeaseReading) {
        // The session's samples before the first own reading are not the lease's.
        let before = self
            .figures
            .filter(|figures| figures.own)
            .map_or(0, |figures| figures.peak_mb);
        self.doubted |= reading.incomplete;
        self.figures = Some(Figures {
            current_mb: reading.current_mb,
            peak_mb: before.max(reading.peak_mb).max(reading.current_mb),
            own: true,
        });
    }

    fn read_session(&mut self, ram_mb: u64) {
        let before = self.figures.map_or(0, |figures| figures.peak_mb);
        self.figures = Some(Figures {
            current_mb: ram_mb,
            peak_mb: before.max(ram_mb),
            own: false,
        });
    }

    fn memory(&self) -> Option<LeaseMemory> {
        self.figures.map(|figures| LeaseMemory {
            current_mb: figures.current_mb,
            peak_mb: figures.peak_mb,
            complete: figures.own && !self.doubted,
            whole_session: !figures.own,
        })
    }
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{GapCause, MeasurementGap};

    use super::*;
    use crate::test_support::{active_lease, profile, session_usage};

    fn lease(id: i64, session: &str) -> Lease {
        active_lease(id, session, profile(4.0, 8_192))
    }

    fn session(name: &str, ram_mb: u64) -> SessionUsage {
        let mut usage = session_usage(name, 1.0);
        usage.usage.ram_mb = ram_mb;
        usage
    }

    fn reading(current_mb: u64, peak_mb: u64) -> LeaseReading {
        LeaseReading {
            current_mb,
            peak_mb,
            incomplete: false,
        }
    }

    fn figures(memory: LeaseMemory) -> (u64, u64, bool, bool) {
        (
            memory.current_mb,
            memory.peak_mb,
            memory.complete,
            memory.whole_session,
        )
    }

    #[test]
    fn test_sample_keeps_the_highest_peak_and_the_latest_current() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        for (current, peak) in [(500, 900), (700, 700), (100, 100)] {
            memories.sample(&leases, &[], &[(LeaseId(1), reading(current, peak))]);
        }
        let memory = memories.get(LeaseId(1)).unwrap();
        assert_eq!(figures(memory), (100, 900, true, false));
    }

    #[test]
    fn test_sample_reads_overlapping_leases_apart() {
        let leases = [lease(1, "a"), lease(2, "a")];
        let mut memories = LeaseMemories::default();
        let readings = [
            (LeaseId(1), reading(600, 800)),
            (LeaseId(2), reading(100, 200)),
        ];
        memories.sample(&leases, &[session("a", 5_000)], &readings);
        assert_eq!(memories.get(LeaseId(1)).unwrap().peak_mb, 800);
        assert_eq!(memories.get(LeaseId(2)).unwrap().peak_mb, 200);
    }

    #[test]
    fn test_sample_follows_the_session_without_a_reading_and_never_completes_it() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        memories.sample(&leases, &[session("a", 2_000)], &[]);
        memories.sample(&leases, &[session("a", 300)], &[]);
        let memory = memories.get(LeaseId(1)).unwrap();
        assert_eq!(figures(memory), (300, 2_000, false, true));
    }

    #[test]
    fn test_sample_drops_the_session_samples_once_the_lease_has_its_own() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        memories.sample(&leases, &[session("a", 2_000)], &[]);
        memories.sample(&leases, &[], &[(LeaseId(1), reading(50, 80))]);
        let memory = memories.get(LeaseId(1)).unwrap();
        assert_eq!(figures(memory), (50, 80, true, false));
    }

    #[test]
    fn test_sample_leaves_a_peak_incomplete_once_its_reading_is_missing() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        let own = [(LeaseId(1), reading(400, 400))];
        memories.sample(&leases, &[], &own);
        memories.sample(&leases, &[session("a", 9_000)], &[]);
        memories.sample(&leases, &[], &own);
        let memory = memories.get(LeaseId(1)).unwrap();
        assert_eq!(figures(memory), (400, 400, false, false));
    }

    #[test]
    fn test_sample_leaves_a_peak_incomplete_after_a_reading_that_missed_something() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        let missed = LeaseReading {
            incomplete: true,
            ..reading(400, 400)
        };
        memories.sample(&leases, &[], &[(LeaseId(1), missed)]);
        memories.sample(&leases, &[], &[(LeaseId(1), reading(400, 400))]);
        assert!(!memories.get(LeaseId(1)).unwrap().complete);
    }

    #[test]
    fn test_sample_leaves_a_peak_incomplete_after_a_measurement_gap() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        let own = [(LeaseId(1), reading(400, 400))];
        let mut left = session("a", 1_000);
        left.gaps = vec![MeasurementGap {
            cause: GapCause::LeftJob,
            pid: None,
            name: None,
        }];
        memories.sample(&leases, &[left], &own);
        memories.sample(&leases, &[session("a", 1_000)], &own);
        assert!(!memories.get(LeaseId(1)).unwrap().complete);
    }

    #[test]
    fn test_doubt_before_the_first_reading_keeps_the_peak_incomplete() {
        let leases = [lease(1, "a")];
        let mut memories = LeaseMemories::default();
        memories.doubt(LeaseId(1));
        assert_eq!(memories.get(LeaseId(1)), None);
        memories.sample(&leases, &[], &[(LeaseId(1), reading(400, 400))]);
        assert!(!memories.get(LeaseId(1)).unwrap().complete);
    }

    #[test]
    fn test_take_and_an_ended_lease_forget_the_figures() {
        let mut memories = LeaseMemories::default();
        let own = [
            (LeaseId(1), reading(400, 400)),
            (LeaseId(2), reading(500, 500)),
        ];
        memories.sample(&[lease(1, "a"), lease(2, "b")], &[], &own);
        assert_eq!(memories.take(LeaseId(1)).unwrap().peak_mb, 400);
        assert_eq!(memories.get(LeaseId(1)), None);
        memories.sample(&[], &[], &[]);
        assert_eq!(memories.get(LeaseId(2)), None);
    }
}
