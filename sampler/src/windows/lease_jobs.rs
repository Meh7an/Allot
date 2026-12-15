//! A strict Job Object per lease, nested for its holder at the grant, so the lease's memory is
//! measured apart from the rest of its session.
//!
//! A process cannot leave a job, so each new one nests under the jobs the holder is already in,
//! and everything the holder starts from then on is a member of all of them. The job's peak is
//! the most committed memory its members held together, processes that exited between two
//! readings included, and needs no limit. The holder's own memory is in it, so the least the
//! holder was read with during the lease is taken off. An older lease's job also holds what
//! newer ones start, which only raises its peak. A job stays as long as the holder is in it, so
//! each one spends a level of nesting for the life of the session, and Windows refuses a job
//! past about 95 levels, for allotd and for every command of the session alike. A holder gets
//! at most [`MAX_JOBS_PER_HOLDER`], which leaves the rest for commands that make jobs of their
//! own and for the holder job a restarted allotd nests.

use std::{collections::HashMap, ptr};

use allot_core::memory::LeaseReading;
use allot_shared::{
    Error, Result,
    types::{Holder, LeaseId},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
            QueryInformationJobObject,
        },
    },
    core::Owned,
};

use crate::windows::jobs::{job_around, open_holder, size_of_u32};

const BYTES_PER_MB: u64 = 1024 * 1024;

/// Room for members in the first query of a job's process list.
const FIRST_MEMBERS: usize = 256;

/// The most lease jobs one holder gets in a run of allotd.
const MAX_JOBS_PER_HOLDER: u32 = 64;

/// The jobs of the leases whose memory is measured.
#[derive(Default)]
pub struct LeaseJobs {
    jobs: HashMap<LeaseId, LeaseJob>,
    /// Jobs ever nested for each holder, by PID and start time: closing one gives no level
    /// back.
    nested: HashMap<(u32, u64), u32>,
}

// Job handles would print as bare addresses; the leases they belong to say more.
impl std::fmt::Debug for LeaseJobs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LeaseJobs")
            .field("leases", &self.jobs.keys())
            .finish()
    }
}

struct LeaseJob {
    job: Owned<HANDLE>,
    /// Open as long as the job, so the holder's PID cannot pass to another process.
    _holder: Owned<HANDLE>,
    holder_pid: u32,
    /// The least committed memory the holder itself was read with, in bytes.
    holder_least: Option<u64>,
}

// SAFETY: a job or process handle names a kernel object of the whole process, which any of its
// threads may use and close.
unsafe impl Send for LeaseJob {}

impl LeaseJobs {
    /// Nests a new strict job for `holder`, which lease `id` is measured by from now on.
    /// Everything the holder starts after this call is in it, so call it at the grant.
    ///
    /// # Errors
    ///
    /// [`Error::Sampler`] when the holder exited or already got [`MAX_JOBS_PER_HOLDER`], or
    /// Windows refuses the job, as it does past the depth limit. The holder is left as it was.
    pub fn open(&mut self, id: LeaseId, holder: &Holder) -> Result<()> {
        let key = (holder.pid, holder.pid_start_time);
        let nested = self.nested.get(&key).copied().unwrap_or_default();
        if nested >= MAX_JOBS_PER_HOLDER {
            return Err(Error::Sampler(format!(
                "holder {} already has {nested} lease jobs, the most one gets",
                holder.pid
            )));
        }
        let process = open_holder(key)
            .ok_or_else(|| Error::Sampler(format!("holder {} is not running", holder.pid)))?;
        let job = job_around(*process, true)
            .map_err(|error| Error::Sampler(format!("nesting a job for the lease: {error}")))?;
        self.nested.insert(key, nested + 1);
        let holder_least = commit_of(&[holder.pid]).remove(&holder.pid);
        self.jobs.insert(
            id,
            LeaseJob {
                job,
                _holder: process,
                holder_pid: holder.pid,
                holder_least,
            },
        );
        Ok(())
    }

    /// What every lease's job holds now and the most it has held since its grant. A job that
    /// cannot be read is left out.
    pub fn readings(&mut self) -> Vec<(LeaseId, LeaseReading)> {
        if self.jobs.is_empty() {
            return Vec::new();
        }
        // Members before peaks: a process that starts in between then raises only the peak.
        let listed: Vec<(LeaseId, Vec<u32>, u64)> = self
            .jobs
            .iter()
            .filter_map(|(id, job)| {
                let members = member_pids(*job.job)?;
                Some((*id, members, peak_bytes(*job.job)?))
            })
            .collect();
        let mut pids: Vec<u32> = listed
            .iter()
            .flat_map(|(_, members, _)| members.iter().copied())
            .chain(self.jobs.values().map(|job| job.holder_pid))
            .collect();
        pids.sort_unstable();
        pids.dedup();
        let commit = commit_of(&pids);
        listed
            .into_iter()
            .filter_map(|(id, members, peak)| {
                let job = self.jobs.get_mut(&id)?;
                if let Some(&held) = commit.get(&job.holder_pid) {
                    job.holder_least = Some(job.holder_least.map_or(held, |least| least.min(held)));
                }
                let current: u64 = members
                    .iter()
                    .filter(|&&pid| pid != job.holder_pid)
                    .filter_map(|pid| commit.get(pid))
                    .sum();
                let reading = LeaseReading {
                    current_mb: current.div_ceil(BYTES_PER_MB),
                    peak_mb: peak
                        .saturating_sub(job.holder_least.unwrap_or_default())
                        .div_ceil(BYTES_PER_MB),
                    incomplete: false,
                    members: Some(members),
                };
                Some((id, reading))
            })
            .collect()
    }

    /// Whether lease `id` has a job.
    pub fn measures(&self, id: LeaseId) -> bool {
        self.jobs.contains_key(&id)
    }

    /// Closes the jobs of the leases `keep` leaves out. Their processes run on.
    pub fn retain(&mut self, keep: impl Fn(LeaseId) -> bool) {
        self.jobs.retain(|id, _| keep(*id));
    }
}

/// The committed memory of each of `pids` that runs and can be read, in bytes.
fn commit_of(pids: &[u32]) -> HashMap<u32, u64> {
    let pids: Vec<Pid> = pids.iter().map(|&pid| Pid::from_u32(pid)).collect();
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        false,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system
        .processes()
        .values()
        // On Windows the virtual memory sysinfo reports is the private commit charge.
        .map(|process| (process.pid().as_u32(), process.virtual_memory()))
        .collect()
}

/// The most committed memory the members of `job`, nested jobs included, held together.
fn peak_bytes(job: HANDLE) -> Option<u64> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // SAFETY: `info` is the extended limit class's structure, and its size is passed.
    unsafe {
        QueryInformationJobObject(
            Some(job),
            JobObjectExtendedLimitInformation,
            (&raw mut info).cast(),
            size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            None,
        )
    }
    .ok()?;
    u64::try_from(info.PeakJobMemoryUsed).ok()
}

/// The processes in `job` and the jobs nested in it.
fn member_pids(job: HANDLE) -> Option<Vec<u32>> {
    let mut capacity = FIRST_MEMBERS;
    loop {
        // The two counts before the IDs take at most two of these words.
        let mut buffer = vec![0_usize; capacity + 2];
        let list = buffer
            .as_mut_ptr()
            .cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        let size = u32::try_from(size_of_val(buffer.as_slice())).ok()?;
        // SAFETY: `buffer` is writable for `size` bytes and aligned for the list, whose ID
        // array may run past the one element its type declares.
        let queried = unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicProcessIdList,
                list.cast(),
                size,
                None,
            )
        };
        // SAFETY: `buffer` holds at least the two counts, zeroed where nothing was written.
        let (assigned, listed) = unsafe {
            (
                usize::try_from((*list).NumberOfAssignedProcesses).ok()?,
                usize::try_from((*list).NumberOfProcessIdsInList).ok()?,
            )
        };
        if assigned > capacity {
            capacity = assigned.saturating_mul(2);
            continue;
        }
        queried.ok()?;
        // SAFETY: the query succeeded, so `listed` IDs were written from the array's start,
        // all inside `buffer`.
        let ids = unsafe {
            std::slice::from_raw_parts(ptr::addr_of!((*list).ProcessIdList).cast::<usize>(), listed)
        };
        return Some(
            ids.iter()
                .filter_map(|&id| u32::try_from(id).ok())
                .collect(),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        io::{BufRead, BufReader, Write},
        process::{Child, ChildStdin, Command, Stdio},
    };

    use super::*;
    use crate::windows::process;

    const OWN_VAR: &str = "ALLOT_SAMPLER_TEST_OWN_MB";
    const COMMIT_VAR: &str = "ALLOT_SAMPLER_TEST_COMMIT_MB";
    const PARENT: &str = "windows::lease_jobs::tests::memory_holder_helper";
    const COMMITTER: &str = "windows::lease_jobs::tests::commit_helper";
    /// More than the test binary and its start-up need, so it stands out in a peak.
    const BIG_MB: u64 = 400;
    const SMALL_MB: u64 = 100;
    /// Far more levels than Windows nests, so the loop ends even if it ever allowed more.
    const MOST_LEVELS: u32 = 1_000;

    fn commit(mb: u64) -> Vec<u8> {
        let bytes = usize::try_from(mb * BYTES_PER_MB).unwrap();
        std::hint::black_box(vec![0_u8; bytes])
    }

    /// Not a test: a child of [`memory_holder_helper`] that commits
    /// `ALLOT_SAMPLER_TEST_COMMIT_MB` and exits at once.
    #[test]
    #[ignore = "helper process for the lease job tests"]
    fn commit_helper() {
        if let Some(mb) = env::var(COMMIT_VAR).ok().and_then(|mb| mb.parse().ok()) {
            drop(commit(mb));
        }
    }

    /// Not a test: a stand-in holder. Commits `ALLOT_SAMPLER_TEST_OWN_MB` of its own, then for
    /// each number read from stdin runs a child that commits that many MB, and says `done`.
    #[test]
    #[ignore = "helper process for the lease job tests"]
    fn memory_holder_helper() {
        let Some(own) = env::var(OWN_VAR).ok().and_then(|mb| mb.parse().ok()) else {
            return;
        };
        let held = commit(own);
        println!("ready");
        std::io::stdout().flush().unwrap();
        for line in BufReader::new(std::io::stdin()).lines() {
            Command::new(env::current_exe().unwrap())
                .args([COMMITTER, "--exact", "--ignored"])
                .env(COMMIT_VAR, line.unwrap())
                .env_remove(OWN_VAR)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            println!("done");
            std::io::stdout().flush().unwrap();
        }
        drop(held);
    }

    /// A stand-in holder process of this test, the only process the tests put in jobs.
    struct StandIn {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: std::io::Lines<BufReader<std::process::ChildStdout>>,
    }

    impl StandIn {
        fn start(own_mb: u64) -> Self {
            let mut child = Command::new(env::current_exe().unwrap())
                .args([PARENT, "--exact", "--ignored", "--quiet", "--nocapture"])
                .env(OWN_VAR, own_mb.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let stdin = child.stdin.take();
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut stand_in = Self {
                child,
                stdin,
                lines,
            };
            stand_in.wait_for("ready");
            stand_in
        }

        fn holder(&self) -> Holder {
            Holder {
                session: allot_shared::types::SessionKey("stand-in".into()),
                pid: self.child.id(),
                pid_start_time: process::start_time_of(self.child.id()).unwrap(),
            }
        }

        fn wait_for(&mut self, word: &str) {
            let found = self
                .lines
                .by_ref()
                .map_while(std::result::Result::ok)
                .any(|line| line.trim() == word);
            assert!(found, "the stand-in never said {word}");
        }

        /// Runs a child that commits `mb` and has exited when this returns.
        fn run_child(&mut self, mb: u64) {
            writeln!(self.stdin.as_mut().unwrap(), "{mb}").unwrap();
            self.wait_for("done");
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            drop(self.stdin.take());
            let _ = self.lines.by_ref().count();
            let _ = self.child.wait();
        }
    }

    fn reading(jobs: &mut LeaseJobs, id: i64) -> LeaseReading {
        jobs.readings()
            .into_iter()
            .find(|(lease, _)| *lease == LeaseId(id))
            .expect("the lease's job is read")
            .1
    }

    #[test]
    fn test_lease_job_peak_keeps_a_child_that_exited_before_the_reading() {
        let mut stand_in = StandIn::start(0);
        let mut jobs = LeaseJobs::default();
        jobs.open(LeaseId(1), &stand_in.holder()).unwrap();
        stand_in.run_child(BIG_MB);

        let reading = reading(&mut jobs, 1);
        assert!(reading.peak_mb >= BIG_MB, "{reading:?}");
        assert!(reading.current_mb < BIG_MB / 2, "{reading:?}");
        assert!(!reading.incomplete);
    }

    #[test]
    fn test_lease_job_peak_leaves_out_what_the_holder_held_at_the_grant() {
        let mut stand_in = StandIn::start(BIG_MB);
        let mut jobs = LeaseJobs::default();
        jobs.open(LeaseId(1), &stand_in.holder()).unwrap();
        stand_in.run_child(SMALL_MB);

        // Never below the child's memory, which it would read were the holder's memory taken
        // off a peak that did not count it.
        let reading = reading(&mut jobs, 1);
        assert!(reading.peak_mb >= SMALL_MB, "{reading:?}");
        assert!(reading.peak_mb < BIG_MB, "{reading:?}");
    }

    #[test]
    fn test_lease_jobs_of_one_holder_keep_their_own_peaks() {
        let mut stand_in = StandIn::start(0);
        let holder = stand_in.holder();
        let mut jobs = LeaseJobs::default();
        jobs.open(LeaseId(1), &holder).unwrap();
        stand_in.run_child(BIG_MB);
        jobs.open(LeaseId(2), &holder).unwrap();
        stand_in.run_child(SMALL_MB);

        let older = reading(&mut jobs, 1);
        let newer = reading(&mut jobs, 2);
        assert!(older.peak_mb >= BIG_MB, "{older:?}");
        assert!(
            newer.peak_mb >= SMALL_MB && newer.peak_mb < BIG_MB,
            "{newer:?}"
        );
    }

    #[test]
    fn test_lease_job_of_a_holder_that_exited_is_refused() {
        let stand_in = StandIn::start(0);
        let holder = stand_in.holder();
        drop(stand_in);
        let mut jobs = LeaseJobs::default();
        assert!(jobs.open(LeaseId(1), &holder).is_err());
        assert!(jobs.readings().is_empty());
    }

    #[test]
    fn test_lease_jobs_stop_at_the_most_one_holder_gets_even_once_closed() {
        let stand_in = StandIn::start(0);
        let holder = stand_in.holder();
        let mut jobs = LeaseJobs::default();
        for id in 1..=i64::from(MAX_JOBS_PER_HOLDER) {
            jobs.open(LeaseId(id), &holder).unwrap();
        }
        // The levels stay spent after the jobs close.
        jobs.retain(|id| id == LeaseId(1));
        assert_eq!(jobs.readings().len(), 1);
        assert!(jobs.open(LeaseId(1_000), &holder).is_err());
        assert!(!jobs.measures(LeaseId(1_000)));
    }

    #[test]
    fn test_nesting_past_the_depth_limit_is_refused_and_the_holder_runs_on() {
        let mut stand_in = StandIn::start(0);
        let holder = stand_in.holder();
        let process = open_holder((holder.pid, holder.pid_start_time)).unwrap();
        let mut nested = Vec::new();
        let refused = (1..=MOST_LEVELS).find(|_| {
            job_around(*process, true)
                .map(|job| nested.push(job))
                .is_err()
        });
        let refused = refused.expect("Windows limits how deep jobs nest");
        // The cap leaves room below the limit.
        assert!(
            refused > MAX_JOBS_PER_HOLDER,
            "only {refused} level(s) before the limit"
        );

        stand_in.run_child(SMALL_MB);
        let deepest = peak_bytes(**nested.last().unwrap()).unwrap();
        assert!(deepest >= SMALL_MB * BYTES_PER_MB, "{deepest}");
    }
}
