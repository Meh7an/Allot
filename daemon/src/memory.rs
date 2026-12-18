//! Each active lease's memory while it runs: the job Windows nests for a lease at its grant, or
//! the cgroup of a Linux lease's scope, followed from sample to sample by [`LeaseMemories`].

use std::sync::{Mutex, MutexGuard, PoisonError};

use allot_core::{
    memory::{LeaseMemories, LeaseReading},
    process::ProcessTable,
};
use allot_shared::{
    config::Config,
    types::{Lease, LeaseId, LeaseMemory, SessionUsage},
};

/// What allotd knows about the memory of each active lease.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    book: Mutex<LeaseMemories>,
    #[cfg(windows)]
    jobs: Mutex<allot_sampler::LeaseJobs>,
}

impl Memory {
    /// Starts measuring `lease`, just granted, apart from its session where the OS can.
    /// `processes` is the latest sample's, which says how the holder is tracked, and `sessions`
    /// its usage, which says what the holder's session ran before the lease's job was made.
    pub(crate) fn granted(
        &self,
        lease: &Lease,
        config: &Config,
        processes: &ProcessTable,
        sessions: &[SessionUsage],
    ) {
        #[cfg(windows)]
        if wants_job(lease, config, processes) {
            // Not matched on directly: the jobs must be unlocked before the figures are.
            let opened = lock(&self.jobs).open(lease.id, &lease.holder);
            match opened {
                Ok(()) => {
                    let session = sessions
                        .iter()
                        .find(|usage| usage.holder.session == lease.holder.session);
                    if let Some(session) = session {
                        lock(&self.book).granted(lease.id, lease.holder.pid, &session.processes);
                    }
                }
                Err(error) => tracing::info!(
                    lease = lease.id.0,
                    "its memory peak stays incomplete: {error}"
                ),
            }
        }
        #[cfg(not(windows))]
        let _ = (lease, config, processes, sessions);
    }

    /// Folds one sample in, with `scoped` the readings of the leases' cgroups and `sessions`
    /// the usage a lease without a job or cgroup follows.
    pub(crate) fn sample(
        &self,
        leases: &[Lease],
        sessions: &[SessionUsage],
        scoped: Vec<(LeaseId, LeaseReading)>,
    ) {
        #[cfg(windows)]
        let scoped = {
            let mut readings = scoped;
            let mut jobs = lock(&self.jobs);
            jobs.retain(|id| is_active(leases, id));
            readings.extend(jobs.readings());
            readings
        };
        let outgrown = lock(&self.book).sample(leases, sessions, &scoped);
        for (id, grown_mb) in outgrown {
            tracing::info!(
                lease = id.0,
                grown_mb,
                "memory grew outside the lease's job, its peak is incomplete"
            );
        }
    }

    /// The memory of lease `id` as it ends, after a last reading of its job, or `scoped`, the
    /// last one of its cgroup. Call it while the lease's processes still run.
    pub(crate) fn finish(&self, id: LeaseId, scoped: Option<LeaseReading>) -> Option<LeaseMemory> {
        let mut book = lock(&self.book);
        #[cfg(windows)]
        {
            let mut jobs = lock(&self.jobs);
            let last = jobs.readings().into_iter().find(|(lease, _)| *lease == id);
            match last {
                Some((_, reading)) => book.read(id, &reading),
                None if jobs.measures(id) => book.doubt(id),
                None => {}
            }
        }
        if let Some(reading) = scoped {
            book.read(id, &reading);
        }
        book.take(id)
    }

    /// Marks the peak of lease `id` incomplete for the rest of its run.
    pub(crate) fn doubt(&self, id: LeaseId) {
        lock(&self.book).doubt(id);
    }

    /// The memory of lease `id`; `None` before its first sample.
    pub(crate) fn get(&self, id: LeaseId) -> Option<LeaseMemory> {
        lock(&self.book).get(id)
    }
}

/// A poisoned lock still holds the figures; a panic elsewhere must not stop the measuring.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(windows)]
fn is_active(leases: &[Lease], id: LeaseId) -> bool {
    leases
        .iter()
        .any(|lease| lease.id == id && lease.state == allot_shared::types::LeaseState::Active)
}

/// Whether `lease` gets a job of its own. Each job costs the holder a level of nesting for the
/// life of its session, so only a lease a RAM resize could lower gets one, and only where the
/// holder already runs in a strict job: nesting a strict one in a loose one would change how
/// the session's commands behave.
#[cfg(any(windows, test))]
fn wants_job(lease: &Lease, config: &Config, processes: &ProcessTable) -> bool {
    use allot_shared::types::{LeaseKind, ResizeHold};

    let holder = &lease.holder;
    config.windows.lease_peaks
        && config.windows.strict_jobs
        && config.resize.enabled
        && config.resize.ram_enabled
        && lease.kind == LeaseKind::Normal
        && lease.resize_hold != Some(ResizeHold::Pinned)
        // Only strict jobs report their members.
        && processes.job_of(holder.pid) == Some((holder.pid, holder.pid_start_time))
}

#[cfg(test)]
mod tests {
    use allot_core::sampler::RawProcess;
    use allot_shared::types::{
        Holder, JobProfile, LeaseKind, LeaseState, ResizeHold, ResourceUsage, SessionKey,
    };

    use super::*;

    const HOLDER: (u32, u64) = (10, 50);

    fn lease() -> Lease {
        Lease {
            id: LeaseId(1),
            holder: Holder {
                session: SessionKey("s".into()),
                pid: HOLDER.0,
                pid_start_time: HOLDER.1,
            },
            kind: LeaseKind::Normal,
            state: LeaseState::Active,
            class: None,
            profile: JobProfile {
                cores: 4.0,
                ram_mb: 8_192,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 600,
            },
            label: "cargo build".into(),
            cwd: String::new(),
            requested_at_ms: 0,
            granted_at_ms: Some(0),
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

    fn table(job: Option<(u32, u64)>) -> ProcessTable {
        ProcessTable::new(&[RawProcess {
            pid: HOLDER.0,
            parent_pid: None,
            name: "claude.exe".into(),
            exe: None,
            start_time: HOLDER.1,
            usage: ResourceUsage::default(),
            job,
            session_id: None,
            shell: None,
        }])
    }

    fn measuring() -> Config {
        let mut config = Config::default();
        config.windows.lease_peaks = true;
        config
    }

    #[test]
    fn test_wants_job_needs_every_switch_on_and_a_holder_in_its_own_strict_job() {
        let in_own = table(Some(HOLDER));
        assert!(wants_job(&lease(), &measuring(), &in_own));
        assert!(!wants_job(&lease(), &Config::default(), &in_own));

        let off: [fn(&mut Config); 3] = [
            |config| config.windows.strict_jobs = false,
            |config| config.resize.enabled = false,
            |config| config.resize.ram_enabled = false,
        ];
        for turn_off in off {
            let mut config = measuring();
            turn_off(&mut config);
            assert!(!wants_job(&lease(), &config, &in_own));
        }
        // No strict job yet, or a nested Claude session inside another holder's job.
        assert!(!wants_job(&lease(), &measuring(), &table(None)));
        assert!(!wants_job(&lease(), &measuring(), &table(Some((9, 40)))));
    }

    #[test]
    fn test_wants_job_leaves_out_benchmarks_and_pinned_leases() {
        let in_own = table(Some(HOLDER));
        let benchmark = Lease {
            kind: LeaseKind::BenchmarkExclusive,
            ..lease()
        };
        let pinned = Lease {
            resize_hold: Some(ResizeHold::Pinned),
            ..lease()
        };
        assert!(!wants_job(&benchmark, &measuring(), &in_own));
        assert!(!wants_job(&pinned, &measuring(), &in_own));
    }
}
