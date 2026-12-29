//! Each active lease's memory while it runs: the cgroup of a Linux lease's scope, or its
//! session's processes elsewhere, followed from sample to sample by [`LeaseMemories`].
//!
//! Windows could measure a lease apart in a job nested around its holder, and allotd once did.
//! It must not: a process never leaves a job, so every lease cost the session a level of nesting
//! for good, and past about 100 no command of the session can put a child in a job of its own.

use std::sync::{Mutex, MutexGuard, PoisonError};

use allot_core::memory::{LeaseMemories, LeaseReading};
use allot_shared::types::{Lease, LeaseId, LeaseMemory, SessionUsage};

/// What allotd knows about the memory of each active lease.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    book: Mutex<LeaseMemories>,
}

impl Memory {
    /// Folds one sample in, with `scoped` the readings of the leases' cgroups and `sessions`
    /// the usage a lease without a cgroup follows.
    pub(crate) fn sample(
        &self,
        leases: &[Lease],
        sessions: &[SessionUsage],
        scoped: Vec<(LeaseId, LeaseReading)>,
    ) {
        self.lock().sample(leases, sessions, &scoped);
    }

    /// The memory of lease `id` as it ends, after `scoped`, the last reading of its cgroup.
    /// Call it while the lease's processes still run.
    pub(crate) fn finish(&self, id: LeaseId, scoped: Option<LeaseReading>) -> Option<LeaseMemory> {
        let mut book = self.lock();
        if let Some(reading) = scoped {
            book.read(id, &reading);
        }
        book.take(id)
    }

    /// Marks the peak of lease `id` incomplete for the rest of its run.
    pub(crate) fn doubt(&self, id: LeaseId) {
        self.lock().doubt(id);
    }

    /// The memory of lease `id`; `None` before its first sample.
    pub(crate) fn get(&self, id: LeaseId) -> Option<LeaseMemory> {
        self.lock().get(id)
    }

    /// A poisoned lock still holds the figures; a panic elsewhere must not stop the measuring.
    fn lock(&self) -> MutexGuard<'_, LeaseMemories> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
