//! What `GET /ui/state` and the history say about each lease's memory, and that measuring it
//! costs a session on Windows no nested jobs.

mod common;

use allot_shared::{
    api::{AcquireRequest, AcquireResponse, ProfileSpec},
    types::{Holder, JobProfile, JobRun, LeaseId, LeaseKind, LeaseMemory, ResourceUsage},
    ui::UiState,
};
use allotd::db::repo;
use common::{ALICE_PID, Daemon, alice, send};

/// The fingerprint of the runs these tests record: the label in an unnamed directory.
const JOB: &str = "cargo build|";

fn now_ms() -> i64 {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

/// A lease small enough to start at once on the fake machine.
async fn acquire(daemon: &Daemon, holder: Holder) -> AcquireResponse {
    let request = AcquireRequest {
        holder,
        profile: ProfileSpec::Custom(JobProfile {
            cores: 1.0,
            ram_mb: 1_024,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: 600,
        }),
        kind: LeaseKind::Normal,
        min_cores: None,
        min_ram_mb: None,
        label: "cargo build".into(),
        cwd: None,
        wait_timeout_secs: 5,
        automatic: None,
    };
    let response = send(daemon.post("/leases").json(&request)).await;
    response.json().await.unwrap()
}

async fn release(daemon: &Daemon, id: LeaseId, session: &str) {
    daemon
        .delete(&format!("/leases/{}?session={session}", id.0))
        .await;
}

/// The memory of the one active lease, after two more samples.
async fn memory(daemon: &Daemon) -> LeaseMemory {
    daemon.wait_for_samples_after(now_ms(), 2).await;
    let state: UiState = daemon.get("/ui/state").await.json().await.unwrap();
    state.active[0].memory.expect("the lease is measured")
}

fn last_run(daemon: &Daemon) -> JobRun {
    repo::recent_job_runs(&mut daemon.db(), JOB, 1)
        .unwrap()
        .remove(0)
}

/// Without a cgroup of its own, as on Windows, macOS, and Linux without scopes, a lease follows
/// its session and its peak is never complete.
#[tokio::test]
async fn test_lease_without_its_own_measurement_follows_its_session_and_stays_incomplete() {
    let daemon = Daemon::start().await;
    {
        let mut machine = daemon.machine.lock().unwrap();
        let claude = machine.processes.iter_mut().find(|p| p.pid == ALICE_PID);
        claude.unwrap().usage = ResourceUsage {
            ram_mb: 700,
            ..ResourceUsage::default()
        };
    }
    let lease = acquire(&daemon, alice()).await.lease;

    let measured = memory(&daemon).await;
    let session = LeaseMemory {
        current_mb: 700,
        peak_mb: 700,
        complete: false,
        whole_session: true,
    };
    assert_eq!(measured, session);

    release(&daemon, lease.id, "alice").await;
    assert_eq!(last_run(&daemon).lease_peak_ram_mb, None);
}

#[cfg(windows)]
mod windows {
    use std::{
        env,
        io::{BufRead, BufReader, Lines, Write},
        process::{Child, ChildStdin, ChildStdout, Command, Stdio},
        sync::{Arc, Mutex},
        time::Duration,
    };

    use allot_core::sampler::{RawSample, Sampler};
    use allot_sampler::{SystemSampler, job_headroom, process_table};
    use allot_shared::{
        api::{BindRequest, RegisterSessionRequest},
        config::Config,
        types::{LeaseState, SessionKey},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::common::{FakeSampler, idle_machine, process};

    const HOLD_VAR: &str = "ALLOT_DAEMON_TEST_HOLD";
    const HOLDER: &str = "windows::holder_helper";
    const COMMAND: &str = "windows::command_helper";
    const ANSWER: &str = "headroom ";
    /// Far more levels than Windows nests.
    const MOST_LEVELS: u32 = 1_000;
    /// Leases of one session, more than Windows nests jobs, taken over two runs of allotd.
    const LEASES_PER_RUN: u32 = 75;
    const RUNS: u32 = 2;

    /// Not a test: a command of the stand-in session. Puts a child of its own in one new job
    /// after another, as CMake does with one, and says how many Windows took.
    #[test]
    #[ignore = "helper process for the nested job test"]
    fn command_helper() {
        if env::var(HOLD_VAR).is_ok() {
            println!("\n{ANSWER}{}", job_headroom(MOST_LEVELS).unwrap());
        }
    }

    /// Not a test: a stand-in `claude.exe`. For each line read from stdin it runs
    /// [`command_helper`] and passes its answer on.
    #[test]
    #[ignore = "helper process for the nested job test"]
    fn holder_helper() {
        if env::var(HOLD_VAR).is_err() {
            return;
        }
        for line in BufReader::new(std::io::stdin()).lines() {
            line.unwrap();
            let output = Command::new(env::current_exe().unwrap())
                .args([COMMAND, "--exact", "--ignored", "--quiet", "--nocapture"])
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&output.stdout).into_owned();
            let answer = output.lines().find(|line| line.starts_with(ANSWER));
            println!("\n{}", answer.unwrap_or("headroom unknown"));
            std::io::stdout().flush().unwrap();
        }
    }

    /// The only process the daemon under test puts in jobs: a child of this test.
    struct StandIn {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: Lines<BufReader<ChildStdout>>,
    }

    impl StandIn {
        fn start() -> Self {
            let mut child = Command::new(env::current_exe().unwrap())
                .args([HOLDER, "--exact", "--ignored", "--quiet", "--nocapture"])
                .env(HOLD_VAR, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let stdin = child.stdin.take();
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            Self {
                child,
                stdin,
                lines,
            }
        }

        fn holder(&self) -> Holder {
            let pid = self.child.id();
            let started = process_table().get(pid).map(|node| node.start_time);
            Holder {
                session: SessionKey("carol".into()),
                pid,
                pid_start_time: started.expect("the stand-in runs"),
            }
        }

        /// How many jobs a command of the stand-in can still nest around its own child.
        fn headroom(&mut self) -> u32 {
            writeln!(self.stdin.as_mut().unwrap(), "count").unwrap();
            let answer = self
                .lines
                .by_ref()
                .map_while(Result::ok)
                .find_map(|line| line.strip_prefix(ANSWER).map(str::to_owned));
            let answer = answer.expect("the stand-in answers");
            answer.trim().parse().expect("its command counted")
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            drop(self.stdin.take());
            let _ = self.lines.by_ref().count();
            let _ = self.child.wait();
        }
    }

    /// The fake machine, with holders tracked in real jobs.
    struct RealJobs {
        machine: FakeSampler,
        jobs: SystemSampler,
    }

    impl Sampler for RealJobs {
        fn track_holders(&mut self, holders: &[Holder]) {
            self.jobs.track_holders(holders);
        }

        fn set_strict_jobs(&mut self, strict: bool) {
            self.jobs.set_strict_jobs(strict);
        }

        fn sample(&mut self) -> allot_shared::Result<RawSample> {
            self.machine.sample()
        }
    }

    /// A daemon on the files in `dir` that `holder` has registered with.
    async fn serve(dir: TempDir, machine: Arc<Mutex<RawSample>>, holder: &Holder) -> Daemon {
        let mut config = Config::default();
        // What nested a job per lease up to 0.11.0.
        config.windows.lease_peaks = true;
        let sampled = machine.clone();
        let poll = Duration::from_millis(20);
        let daemon = Daemon::serve(dir, config, machine, poll, move |options| {
            options.sampler = Box::new(move || {
                Ok(Box::new(RealJobs {
                    machine: FakeSampler(sampled),
                    jobs: SystemSampler::new()?,
                }) as Box<dyn Sampler>)
            });
        })
        .await;
        let registration = RegisterSessionRequest {
            holder: holder.clone(),
        };
        send(daemon.post("/sessions").json(&registration)).await;
        daemon.wait_for_samples_after(now_ms(), 2).await;
        daemon
    }

    async fn bind(daemon: &Daemon, id: LeaseId) {
        let request = BindRequest {
            tool_use_id: format!("toolu_{}", id.0),
            command: Some("cargo build".into()),
        };
        let path = format!("/leases/{}/bind?session=carol", id.0);
        let response = send(daemon.post(&path).json(&request)).await;
        assert!(response.status().is_success(), "{}", response.status());
    }

    #[tokio::test]
    async fn test_leases_of_a_long_session_leave_its_commands_room_to_nest_jobs() {
        let mut stand_in = StandIn::start();
        let holder = stand_in.holder();
        let before = stand_in.headroom();

        let machine = Arc::new(Mutex::new(idle_machine()));
        // Listed as the sampler lists a holder in its own strict job.
        let mut listed = process(holder.pid, holder.pid_start_time);
        listed.job = Some((holder.pid, holder.pid_start_time));
        machine.lock().unwrap().processes.push(listed);

        let mut dir = TempDir::new().unwrap();
        for _ in 0..RUNS {
            let mut daemon = serve(dir, machine.clone(), &holder).await;
            for _ in 0..LEASES_PER_RUN {
                let lease = acquire(&daemon, holder.clone()).await.lease;
                assert_eq!(lease.state, LeaseState::Active);
                bind(&daemon, lease.id).await;
                release(&daemon, lease.id, "carol").await;
            }
            daemon.stop_server().await;
            dir = daemon.dir;
        }

        // One level per run of allotd, for the session's own job, and none per lease.
        assert_eq!(stand_in.headroom(), before - RUNS);
    }
}
