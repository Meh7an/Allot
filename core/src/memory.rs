//! Each active lease's memory while it runs: what it holds now, the most it held, and whether
//! that peak is the whole one.
//!
//! A RAM resize may lower a lease only on a whole peak, and a peak that reads low is the
//! dangerous error, so anything that may have gone unmeasured marks the peak incomplete for the
//! rest of the run. A lease with no job or cgroup of its own, as on macOS, follows its session's
//! RAM, which is never a whole peak.
//!
//! A lease's job holds only what started after it was made. A command's shell that already ran,
//! or a build server started earlier, does its work outside it, so what the session runs outside
//! the job is followed too: once it has grown by [`OUTSIDE_MB`], the peak is incomplete.

use std::collections::{HashMap, HashSet};

use allot_shared::types::{Lease, LeaseId, LeaseMemory, LeaseState, ProcessUsage, SessionUsage};

/// How much the processes outside a lease's job must grow before the job is taken to miss part
/// of the lease's work: more than a helper warming up, far less than the builds it missed held.
pub const OUTSIDE_MB: u64 = 512;

/// One reading of the job or cgroup that holds a lease's processes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseReading {
    /// What it holds now, in MB.
    pub current_mb: u64,
    /// The most it held, since the grant or since the previous reading, in MB.
    pub peak_mb: u64,
    /// Whether something may have gone unmeasured since the previous reading.
    pub incomplete: bool,
    /// The processes in it, where the session's others are to be followed: a Windows job.
    pub members: Option<Vec<u32>>,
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
    outside: Outside,
}

/// What a lease's session runs outside the lease's job, followed from the grant.
#[derive(Debug, Default)]
struct Outside {
    /// Every process the job was read with.
    members: HashSet<u32>,
    /// The session's processes at the previous sample. One listed at two samples in a row ran
    /// while the job was read in between, so it is a member by now if it ever will be.
    previous: HashSet<u32>,
    /// The least the processes outside the job have held, in MB.
    least_mb: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Figures {
    current_mb: u64,
    peak_mb: u64,
    /// Whether they are the lease's own, not its session's.
    own: bool,
}

impl LeaseMemories {
    /// Notes what lease `id`'s session ran when the lease's job was made for `holder`: all of
    /// its `processes` but the holder are outside the job.
    pub fn granted(&mut self, id: LeaseId, holder: u32, processes: &[ProcessUsage]) {
        let others = processes.iter().filter(|process| process.pid != holder);
        self.leases.entry(id).or_default().outside = Outside {
            members: HashSet::new(),
            previous: processes.iter().map(|process| process.pid).collect(),
            least_mb: Some(others.map(|process| process.usage.ram_mb).sum()),
        };
    }

    /// Folds one sample in: each active lease of `leases` takes its own reading from
    /// `readings`, or the RAM of its session in `sessions` while it has never had one, and the
    /// leases no longer active are forgotten. A session with a measurement gap leaves the
    /// peaks of its leases incomplete, as does growth outside a lease's job; the leases this
    /// sample found such growth for are returned with its MB.
    pub fn sample(
        &mut self,
        leases: &[Lease],
        sessions: &[SessionUsage],
        readings: &[(LeaseId, LeaseReading)],
    ) -> Vec<(LeaseId, u64)> {
        let mut outgrown = Vec::new();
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
                Some((_, reading)) => {
                    if let (Some(members), Some(session)) = (&reading.members, session) {
                        let grown =
                            tracked
                                .outside
                                .grown(lease.holder.pid, members, &session.processes);
                        if grown >= OUTSIDE_MB && !tracked.doubted {
                            tracked.doubted = true;
                            outgrown.push((lease.id, grown));
                        }
                    }
                    tracked.read(reading);
                }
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
        outgrown
    }

    /// Adds a reading of lease `id` taken between two samples, such as its last one.
    pub fn read(&mut self, id: LeaseId, reading: &LeaseReading) {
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

impl Outside {
    /// How much the processes outside the job hold now beyond the least they held, in MB,
    /// given the job's `members` and the session's `processes` of this sample.
    fn grown(&mut self, holder: u32, members: &[u32], processes: &[ProcessUsage]) -> u64 {
        self.members.extend(members);
        // Nothing to compare with yet.
        let first = self.previous.is_empty();
        let held: u64 = processes
            .iter()
            .filter(|process| {
                process.pid != holder
                    && self.previous.contains(&process.pid)
                    && !self.members.contains(&process.pid)
            })
            .map(|process| process.usage.ram_mb)
            .sum();
        self.previous = processes.iter().map(|process| process.pid).collect();
        if first {
            return 0;
        }
        let least = self.least_mb.map_or(held, |least| least.min(held));
        self.least_mb = Some(least);
        held - least
    }
}

impl Tracked {
    fn read(&mut self, reading: &LeaseReading) {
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
    use allot_shared::types::{GapCause, MeasurementGap, ResourceUsage};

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
            members: None,
        }
    }

    /// The holder of [`session`]'s processes, as PID 1.
    const HOLDER: u32 = 1;

    /// A sample of session `a` running the holder and `others`, as PID and MB.
    fn running(others: &[(u32, u64)]) -> SessionUsage {
        let mut usage = session("a", 0);
        usage.processes = std::iter::once(&(HOLDER, 300))
            .chain(others)
            .map(|&(pid, ram_mb)| ProcessUsage {
                pid,
                name: format!("p{pid}"),
                exe: None,
                usage: ResourceUsage {
                    ram_mb,
                    ..ResourceUsage::default()
                },
            })
            .collect();
        usage
    }

    /// What one sample shows: the job's members, and the processes running then.
    type Sample<'a> = (&'a [u32], &'a [(u32, u64)]);

    /// A lease whose job was made while `at_grant` ran, then sampled as `samples` say.
    /// Returns what outgrew the job.
    fn outgrows(at_grant: &[(u32, u64)], samples: &[Sample]) -> Vec<u64> {
        let mut lease = lease(1, "a");
        lease.holder.pid = HOLDER;
        let leases = [lease];
        let mut memories = LeaseMemories::default();
        memories.granted(LeaseId(1), HOLDER, &running(at_grant).processes);
        let mut outgrown = Vec::new();
        for &(members, others) in samples {
            let held = LeaseReading {
                members: Some(members.to_vec()),
                ..reading(20, 20)
            };
            let found = memories.sample(&leases, &[running(others)], &[(LeaseId(1), held)]);
            outgrown.extend(found.into_iter().map(|(_, mb)| mb));
        }
        let complete = memories.get(LeaseId(1)).unwrap().complete;
        assert_eq!(complete, outgrown.is_empty());
        outgrown
    }

    #[test]
    fn test_sample_marks_a_peak_incomplete_when_a_shell_from_before_the_grant_does_the_work() {
        // The shell 5 ran before the job was made, so what it starts is in no job of the lease;
        // the hook 7 is.
        let build: &[(u32, u64)] = &[(5, 8), (6, 900), (7, 12)];
        let found = outgrows(&[(5, 8)], &[(&[7], build), (&[7], build), (&[7], build)]);
        assert_eq!(found, [900]);
    }

    #[test]
    fn test_sample_marks_a_peak_incomplete_when_a_server_from_before_the_grant_grows() {
        let found = outgrows(&[(4, 100)], &[(&[], &[(4, 100)]), (&[], &[(4, 700)])]);
        assert_eq!(found, [600]);
    }

    #[test]
    fn test_sample_keeps_a_peak_complete_while_only_the_job_grows() {
        // The MCP server 4 stays as it is, and the job's build 6 is as large as it likes.
        let build: &[(u32, u64)] = &[(4, 800), (6, 9_000)];
        let found = outgrows(&[(4, 800)], &[(&[6], build), (&[6], build), (&[6], build)]);
        assert_eq!(found, [] as [u64; 0]);
    }

    #[test]
    fn test_sample_keeps_a_peak_complete_when_a_member_exits_before_the_job_is_read() {
        // Each compiler is in one sample only, gone by the time the job is listed.
        let found = outgrows(
            &[],
            &[(&[], &[(6, 900)]), (&[], &[(8, 900)]), (&[], &[(9, 900)])],
        );
        assert_eq!(found, [] as [u64; 0]);
    }

    #[test]
    fn test_sample_measures_the_growth_outside_from_the_least_held_there() {
        // An earlier command's 2 GB ends, then the lease's own work starts outside the job.
        let found = outgrows(
            &[(4, 2_000)],
            &[
                (&[], &[(4, 2_000)]),
                (&[], &[]),
                (&[], &[(6, 600)]),
                (&[], &[(6, 600)]),
            ],
        );
        assert_eq!(found, [600]);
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
