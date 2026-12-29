//! A Job Object per session holder, so the CPU time of the holder's short-lived descendants
//! counts for its session.
//!
//! A process's load is the change in its CPU time between two refreshes, so a process that
//! exits after a refresh loses its last stretch, and one that starts and exits between two
//! refreshes is never seen. A clean workspace build runs over 300 processes, more than half of
//! them unseen, and its session measured 76 to 81% of its CPU time; the rest read as load from
//! outside the session. Every process a holder starts after joining its job is a member, and
//! the job's accounting keeps the CPU time of members that exited. Each refresh, the job's CPU
//! time minus what its live members were measured with is credited to the holder itself.
//!
//! A process cannot leave a job, so a strict job, one that refuses breakaway, also ties to the
//! session what a command moves out of its process tree: Git Bash's MSYS runtime asks every
//! program it starts to break away from a job that allows it, which cuts the tree of `bash
//! script.sh` from the holder's, and `start` or `Start-Process` launches outlive their parent.
//! Each process's membership is reported with the sample. A program that insists on breaking
//! away fails to start in a strict job, so `windows.strict_jobs` turns strictness off; the job
//! then sets no limits and allows breakaway, and membership is not reported. The setting
//! applies to holders tracked afterwards. A job goes away with its last member.
//!
//! For the same reason each job costs the holder a level of nesting for good, and Windows stops
//! at about 100. So a holder gets one job in a run of allotd, kept while the holder runs even
//! when no session names it for a while, and nothing may nest one per lease or per command.

use std::collections::{HashMap, HashSet};

use allot_shared::types::Holder;
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT,
                JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
                JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
                QueryInformationJobObject, SetInformationJobObject,
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
                PROCESS_TERMINATE,
            },
        },
    },
    core::{BOOL, Owned, PCWSTR},
};

use crate::windows::process;

/// FILETIME ticks (100 ns) per millisecond.
const TICKS_PER_MS: f64 = 10_000.0;

/// A holder process, told apart from a later process with its PID by its start time.
type HolderKey = (u32, u64);

/// A process, told apart from a later process with its PID by its start time.
type ProcessKey = (u32, u64);

/// The jobs of the holders the sampler was last told about.
#[derive(Default)]
pub(crate) struct HolderJobs {
    holders: HashMap<HolderKey, Tracked>,
    /// The jobs of holders that still run but were left out of the latest list, for their
    /// return: two processes that share a session take turns in it.
    parked: HashMap<HolderKey, HolderJob>,
    /// Whether jobs made from now on refuse breakaway.
    strict: bool,
    /// The strict job each process was found in, if any. A process joins a job only when it
    /// starts, or when the job is made for it as a holder, so the answer holds while the set
    /// of jobs stays the same.
    memberships: HashMap<ProcessKey, Option<HolderKey>>,
}

// Job handles would print as bare addresses; the count says more.
impl std::fmt::Debug for HolderJobs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HolderJobs")
            .field("holders", &self.holders.len())
            .field("strict", &self.strict)
            .finish()
    }
}

enum Tracked {
    Job(HolderJob),
    /// No job: the holder could not be opened or assigned, or it already runs in another
    /// holder's job, which credits the exited processes of both to that other holder. Not
    /// retried while it stays a holder.
    Untracked,
}

struct HolderJob {
    job: Owned<HANDLE>,
    /// Whether the job refuses breakaway, so its members are reported.
    strict: bool,
    /// The job's total CPU time at the previous refresh, or when it was created.
    cpu_ms: Option<f64>,
    /// CPU time live members were measured with beyond the job's total, owed by later credits.
    owed_ms: f64,
}

impl HolderJob {
    /// The job, measured from now on: what it used while its holder was not tracked is nobody's.
    fn resumed(self) -> Self {
        Self {
            cpu_ms: cpu_ms(*self.job),
            owed_ms: 0.0,
            ..self
        }
    }
}

impl HolderJobs {
    /// Whether the jobs of holders tracked from now on refuse breakaway.
    pub(crate) fn set_strict(&mut self, strict: bool) {
        self.strict = strict;
    }

    /// Starts tracking the holders not tracked yet and stops tracking the ones left out. A
    /// holder that comes back gets the job it had.
    pub(crate) fn track(&mut self, holders: &[Holder]) {
        let keys: Vec<HolderKey> = holders
            .iter()
            .map(|holder| (holder.pid, holder.pid_start_time))
            .collect();
        let left: Vec<HolderKey> = self
            .holders
            .keys()
            .filter(|key| !keys.contains(key))
            .copied()
            .collect();
        let mut changed = !left.is_empty();
        for key in left {
            if let Some(Tracked::Job(job)) = self.holders.remove(&key) {
                self.parked.insert(key, job);
            }
        }
        self.parked.retain(|&key, _| open_holder(key).is_some());
        for key in keys {
            if !self.holders.contains_key(&key) {
                let job = match self.parked.remove(&key) {
                    Some(job) => Some(job.resumed()),
                    None => self.join(key),
                };
                let tracked = job.map_or(Tracked::Untracked, Tracked::Job);
                self.holders.insert(key, tracked);
                changed = true;
            }
        }
        if changed {
            self.memberships.clear();
        }
    }

    /// The holder whose strict job each of `processes` runs in, for those that run in one.
    pub(crate) fn members(
        &mut self,
        processes: impl Iterator<Item = ProcessKey>,
    ) -> HashMap<u32, HolderKey> {
        let strict: Vec<(HolderKey, HANDLE)> = self
            .holders
            .iter()
            .filter_map(|(key, tracked)| match tracked {
                Tracked::Job(job) if job.strict => Some((*key, *job.job)),
                _ => None,
            })
            .collect();
        let keys: Vec<ProcessKey> = processes.collect();
        if strict.is_empty() {
            self.memberships.clear();
            return HashMap::new();
        }
        let live: HashSet<ProcessKey> = keys.iter().copied().collect();
        self.memberships.retain(|key, _| live.contains(key));
        let mut members = HashMap::new();
        for key in keys {
            let holder = *self
                .memberships
                .entry(key)
                .or_insert_with(|| job_of(key, &strict));
            if let Some(holder) = holder {
                members.insert(key.0, holder);
            }
        }
        members
    }

    /// Puts the holder in a new job, unless it already runs in one of the others' jobs.
    fn join(&self, key: HolderKey) -> Option<HolderJob> {
        let holder = open_holder(key)?;
        if self.contains(*holder) {
            return None;
        }
        let job = job_around(*holder, self.strict).ok()?;
        let cpu_ms = cpu_ms(*job);
        Some(HolderJob {
            job,
            strict: self.strict,
            cpu_ms,
            owed_ms: 0.0,
        })
    }

    /// Whether `process` runs in one of the tracked jobs.
    fn contains(&self, process: HANDLE) -> bool {
        self.jobs().any(|job| is_member(process, *job.job))
    }

    fn jobs(&self) -> impl Iterator<Item = &HolderJob> {
        self.holders.values().filter_map(|tracked| match tracked {
            Tracked::Job(job) => Some(job),
            Tracked::Untracked => None,
        })
    }

    /// Cores each tracked holder's job used over the last `interval_ms` that `live_cores`,
    /// the measured load of every process in the latest snapshot, does not account for.
    /// Without an interval, on the sampler's first refresh, only the baselines are recorded.
    ///
    /// Membership is asked per busy process of the snapshot rather than read as the job's
    /// member list: a process that exits between the snapshot and the list would be missing
    /// from it, and its last stretch counted both live and in the job's total.
    pub(crate) fn unseen_cores(
        &mut self,
        interval_ms: Option<f64>,
        live_cores: &HashMap<u32, f32>,
    ) -> Vec<(u32, f32)> {
        if !self.jobs().any(|_| true) {
            return Vec::new();
        }
        let busy: Vec<(Owned<HANDLE>, f32)> = live_cores
            .iter()
            .filter(|&(_, &cores)| cores > 0.0)
            .filter_map(|(&pid, &cores)| {
                // SAFETY: plain FFI call; `Owned` closes the handle. The sampler's process
                // table holds a handle to every process it listed, so one that exited since
                // still opens under its PID.
                let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
                Some((unsafe { Owned::new(opened.ok()?) }, cores))
            })
            .collect();
        let mut credits = Vec::new();
        for (&(pid, _), tracked) in &mut self.holders {
            let Tracked::Job(job) = tracked else {
                continue;
            };
            let Some(total_ms) = cpu_ms(*job.job) else {
                continue;
            };
            let previous_ms = job.cpu_ms.replace(total_ms);
            let (Some(previous_ms), Some(interval_ms)) = (previous_ms, interval_ms) else {
                continue;
            };
            let live_ms: f64 = busy
                .iter()
                .filter(|(process, _)| is_member(**process, *job.job))
                .map(|&(_, cores)| f64::from(cores) * interval_ms)
                .sum();
            let credit_ms = settle(total_ms - previous_ms, live_ms, &mut job.owed_ms);
            if interval_ms > 0.0 {
                credits.push((pid, (credit_ms / interval_ms) as f32));
            }
        }
        credits
    }
}

/// The holder `key`, opened with the access a job needs; `None` once it exited.
fn open_holder((pid, start_time): HolderKey) -> Option<Owned<HANDLE>> {
    let access = PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: plain FFI call; `Owned` closes the handle.
    let holder = unsafe { Owned::new(OpenProcess(access, false, pid).ok()?) };
    (process::start_time(*holder).ok()? == start_time).then_some(holder)
}

/// A new unnamed job with `holder` in it, nested under any it already runs in. A strict job
/// refuses breakaway. Neither sets a memory limit nor ends its processes when it closes.
pub(super) fn job_around(holder: HANDLE, strict: bool) -> windows::core::Result<Owned<HANDLE>> {
    // SAFETY: no attributes and no name make an unnamed job with default security.
    let job = unsafe { Owned::new(CreateJobObjectW(None, PCWSTR::null())?) };
    // Breakaway is an extended limit: the basic class refuses the flag.
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: if strict {
                JOB_OBJECT_LIMIT(0)
            } else {
                JOB_OBJECT_LIMIT_BREAKAWAY_OK
            },
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `limits` is the extended limit class's structure, and its size is passed.
    unsafe {
        SetInformationJobObject(
            *job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
        )
    }?;
    // SAFETY: both handles are open with the access assigning needs.
    unsafe { AssignProcessToJobObject(*job, holder) }?;
    Ok(job)
}

/// The holder of the first of `jobs` the process `key` runs in. A process that cannot be
/// opened, such as a service of another account, is in none: a holder's job only holds what
/// the user started.
fn job_of((pid, start_time): ProcessKey, jobs: &[(HolderKey, HANDLE)]) -> Option<HolderKey> {
    // SAFETY: plain FFI call; `Owned` closes the handle.
    let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    let process = unsafe { Owned::new(opened.ok()?) };
    if process::start_time(*process).ok()? != start_time {
        return None;
    }
    jobs.iter()
        .find(|&&(_, job)| is_member(*process, job))
        .map(|&(holder, _)| holder)
}

/// The CPU time of the job's members that `live_ms` misses, and the debt carried when the
/// live measure exceeds the job's: the two are read a few milliseconds apart, so either can
/// run ahead for one refresh. Settling the debt later keeps the sum of credits exact.
fn settle(job_ms: f64, live_ms: f64, owed_ms: &mut f64) -> f64 {
    let unseen_ms = job_ms - live_ms - *owed_ms;
    *owed_ms = (-unseen_ms).max(0.0);
    unseen_ms.max(0.0)
}

/// The job's total user and kernel time, including members that exited.
fn cpu_ms(job: HANDLE) -> Option<f64> {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: `info` is the accounting class's structure, and its size is passed.
    unsafe {
        QueryInformationJobObject(
            Some(job),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_of_u32::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>(),
            None,
        )
    }
    .ok()?;
    Some((info.TotalUserTime + info.TotalKernelTime) as f64 / TICKS_PER_MS)
}

/// Whether `process` runs in `job` or a job nested in it. A process that exited still
/// answers while a handle to it is open.
fn is_member(process: HANDLE, job: HANDLE) -> bool {
    let mut member = BOOL::default();
    // SAFETY: both handles are open and `member` is a valid BOOL.
    unsafe { IsProcessInJob(process, Some(job), &mut member) }.is_ok() && member.as_bool()
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        io::{BufRead, BufReader, Read, Write},
        process::{Command, Stdio},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use allot_core::sampler::{Sampler, Ties, attribute};
    use allot_shared::types::SessionKey;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    use super::*;
    use crate::windows::SystemSampler;

    const SPAWN_VAR: &str = "ALLOT_SAMPLER_TEST_SPAWN";
    const CPU_MS_VAR: &str = "ALLOT_SAMPLER_TEST_CPU_MS";
    const HOLD_VAR: &str = "ALLOT_SAMPLER_TEST_HOLD";
    const SPAWNER: &str = "windows::jobs::tests::spawner_helper";
    const BURNER: &str = "windows::jobs::tests::burn_cpu_time_helper";
    const HOLDER: &str = "windows::jobs::tests::holder_helper";
    /// CPU time the orphaned burner uses: long enough to outlive a sample a second later.
    const ORPHAN_CPU_MS: u64 = 3_000;
    /// Children the spawner starts one after another.
    const CHILDREN: u32 = 12;
    /// CPU time each child uses; well under a sample interval, so most are never sampled.
    const CHILD_CPU_MS: u64 = 150;

    #[test]
    fn test_settle_credits_the_unseen_time() {
        let mut owed = 0.0;
        assert_eq!(settle(900.0, 400.0, &mut owed), 500.0);
        assert_eq!(owed, 0.0);
    }

    #[test]
    fn test_settle_carries_a_live_overshoot_into_the_next_credit() {
        let mut owed = 0.0;
        assert_eq!(settle(300.0, 400.0, &mut owed), 0.0);
        assert_eq!(owed, 100.0);
        assert_eq!(settle(700.0, 400.0, &mut owed), 200.0);
        assert_eq!(owed, 0.0);
    }

    fn own_cpu_ms() -> u64 {
        let mut times = [Default::default(); 4];
        let [creation, exit, kernel, user] = &mut times;
        // SAFETY: the pseudo handle of the current process has every access right.
        unsafe { GetProcessTimes(GetCurrentProcess(), creation, exit, kernel, user) }.unwrap();
        let ticks = |time: &windows::Win32::Foundation::FILETIME| {
            (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
        };
        (ticks(kernel) + ticks(user)) / 10_000
    }

    /// Not a test: a child of [`spawner_helper`]. Spins until it used
    /// `ALLOT_SAMPLER_TEST_CPU_MS` of CPU time, and does nothing without it.
    #[test]
    #[ignore = "helper process for the holder job tests"]
    fn burn_cpu_time_helper() {
        let Some(target) = env::var(CPU_MS_VAR).ok().and_then(|ms| ms.parse().ok()) else {
            return;
        };
        while own_cpu_ms() < target {
            std::hint::spin_loop();
        }
    }

    /// Not a test: the holder in [`test_holder_job_counts_children_too_short_to_sample`].
    /// Waits for a line on stdin, runs `ALLOT_SAMPLER_TEST_SPAWN` burners one after another,
    /// says `done`, and exits when stdin closes.
    #[test]
    #[ignore = "helper process for the holder job tests"]
    fn spawner_helper() {
        let Some(children) = env::var(SPAWN_VAR).ok().and_then(|n| n.parse::<u32>().ok()) else {
            return;
        };
        let mut stdin = BufReader::new(std::io::stdin());
        stdin.read_line(&mut String::new()).unwrap();
        for _ in 0..children {
            Command::new(env::current_exe().unwrap())
                .args([BURNER, "--exact", "--ignored"])
                .env(CPU_MS_VAR, CHILD_CPU_MS.to_string())
                .env_remove(SPAWN_VAR)
                .stdout(Stdio::null())
                .status()
                .unwrap();
        }
        println!("done");
        std::io::stdout().flush().unwrap();
        stdin.read_to_end(&mut Vec::new()).unwrap();
    }

    #[test]
    fn test_holder_job_counts_children_too_short_to_sample() {
        let mut spawner = Command::new(env::current_exe().unwrap())
            .args([SPAWNER, "--exact", "--ignored", "--quiet", "--nocapture"])
            .env(SPAWN_VAR, CHILDREN.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let holder = Holder {
            session: SessionKey("spawner".into()),
            pid: spawner.id(),
            pid_start_time: process::start_time_of(spawner.id()).unwrap(),
        };
        let (done, finished) = mpsc::channel();
        let output = spawner.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if line.unwrap().trim() == "done" {
                    let _ = done.send(());
                }
            }
        });

        let mut sampler = SystemSampler::new().unwrap();
        sampler.track_holders(std::slice::from_ref(&holder));
        let mut previous_at_ms = Some(sampler.sample().unwrap().taken_at_ms);
        let mut stdin = spawner.stdin.take().unwrap();
        writeln!(stdin, "go").unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut measured_ms = 0.0;
        loop {
            thread::sleep(Duration::from_secs(1));
            let last = finished.try_recv().is_ok();
            let raw = sampler.sample().unwrap();
            let (sessions, _) = attribute(
                &raw.processes,
                std::slice::from_ref(&holder),
                &Ties::default(),
            );
            if let Some(at) = previous_at_ms {
                let interval_ms = (raw.taken_at_ms - at) as f64;
                measured_ms += f64::from(sessions[0].usage.cores) * interval_ms;
            }
            previous_at_ms = Some(raw.taken_at_ms);
            if last {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the spawner did not finish in 60 s"
            );
        }
        drop(stdin);
        spawner.wait().unwrap();

        let burned_ms = f64::from(CHILDREN) * CHILD_CPU_MS as f64;
        // Each child also starts a test binary, so the session may read somewhat more.
        assert!(
            measured_ms >= burned_ms * 0.9 && measured_ms <= burned_ms * 3.0,
            "measured {measured_ms:.0} ms of {burned_ms:.0} ms burned"
        );
    }

    /// Not a test: the holder in [`test_strict_job_counts_a_process_whose_parent_exited`].
    /// Waits for a line on stdin, starts a burner through `cmd /c start`, whose `cmd.exe` exits
    /// at once, says `started`, and exits when stdin closes; exits at once when stdin closes
    /// first.
    #[test]
    #[ignore = "helper process for the holder job tests"]
    fn holder_helper() {
        if env::var(HOLD_VAR).is_err() {
            return;
        }
        let mut stdin = BufReader::new(std::io::stdin());
        if stdin.read_line(&mut String::new()).unwrap() == 0 {
            return;
        }
        let exe = env::current_exe().unwrap();
        Command::new("cmd.exe")
            .args(["/d", "/c", "start", "", "/b"])
            .arg(exe)
            .args([BURNER, "--exact", "--ignored"])
            .env(CPU_MS_VAR, ORPHAN_CPU_MS.to_string())
            .env_remove(HOLD_VAR)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        println!("started");
        std::io::stdout().flush().unwrap();
        stdin.read_to_end(&mut Vec::new()).unwrap();
    }

    #[test]
    fn test_strict_job_counts_a_process_whose_parent_exited() {
        let exe = env::current_exe().unwrap();
        let mut child = Command::new(&exe)
            .args([HOLDER, "--exact", "--ignored", "--quiet", "--nocapture"])
            .env(HOLD_VAR, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let holder = Holder {
            session: SessionKey("holder".into()),
            pid: child.id(),
            pid_start_time: process::start_time_of(child.id()).unwrap(),
        };
        let key = (holder.pid, holder.pid_start_time);
        let mut sampler = SystemSampler::new().unwrap();
        sampler.set_strict_jobs(true);
        sampler.track_holders(std::slice::from_ref(&holder));
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "go").unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let started = lines
            .by_ref()
            .map_while(Result::ok)
            .any(|line| line == "started");
        assert!(started, "the holder started the burner");
        thread::sleep(Duration::from_secs(1));
        let raw = sampler.sample().unwrap();
        let (sessions, _) = attribute(
            &raw.processes,
            std::slice::from_ref(&holder),
            &Ties::default(),
        );
        drop(stdin);
        child.wait().unwrap();

        let name = exe.file_name().unwrap().to_string_lossy();
        let running = |pid: u32| raw.processes.iter().any(|p| p.pid == pid);
        let orphan = raw
            .processes
            .iter()
            .find(|p| p.job == Some(key) && p.pid != holder.pid && p.name == name)
            .expect("the burner runs in the holder's job");
        assert!(
            !orphan.parent_pid.is_some_and(running),
            "cmd.exe still runs"
        );
        assert!(sessions[0].processes.iter().any(|p| p.pid == orphan.pid));
    }

    #[test]
    fn test_track_gives_a_holder_that_comes_back_the_job_it_had() {
        let mut child = Command::new(env::current_exe().unwrap())
            .args([HOLDER, "--exact", "--ignored", "--quiet", "--nocapture"])
            .env(HOLD_VAR, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let key = (child.id(), process::start_time_of(child.id()).unwrap());
        let holder = Holder {
            session: SessionKey("holder".into()),
            pid: key.0,
            pid_start_time: key.1,
        };
        let handle_of = |jobs: &HolderJobs| match &jobs.holders[&key] {
            Tracked::Job(job) => *job.job,
            Tracked::Untracked => panic!("the holder has no job"),
        };
        let mut jobs = HolderJobs::default();
        jobs.track(std::slice::from_ref(&holder));
        let first = handle_of(&jobs);
        for _ in 0..3 {
            jobs.track(&[]);
            assert!(jobs.holders.is_empty());
            jobs.track(std::slice::from_ref(&holder));
            assert_eq!(handle_of(&jobs), first);
        }
        drop(child.stdin.take());
        child.wait().unwrap();
    }

    #[test]
    fn test_members_are_reported_for_strict_jobs_only() {
        let mut child = Command::new(env::current_exe().unwrap())
            .args([HOLDER, "--exact", "--ignored", "--quiet", "--nocapture"])
            .env(HOLD_VAR, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let key = (child.id(), process::start_time_of(child.id()).unwrap());
        let holder = Holder {
            session: SessionKey("holder".into()),
            pid: key.0,
            pid_start_time: key.1,
        };
        let mut jobs = HolderJobs::default();
        jobs.track(std::slice::from_ref(&holder));
        let loose = jobs.members([key].into_iter());
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(
            loose.is_empty(),
            "a job that allows breakaway reports no members"
        );
    }
}
