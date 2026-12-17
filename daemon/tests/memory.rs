//! What `GET /ui/state` and the history say about each lease's memory.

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

/// Without a job or cgroup of its own, as on macOS, on Linux without scopes, and on Windows
/// with `lease_peaks` off, a lease follows its session and its peak is never complete.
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
    };

    use allot_core::sampler::Sampler;
    use allot_sampler::SystemSampler;
    use allot_shared::{api::RegisterSessionRequest, config::Config, types::SessionKey};

    use super::*;

    const COMMIT_VAR: &str = "ALLOT_DAEMON_TEST_COMMIT_MB";
    const HOLD_VAR: &str = "ALLOT_DAEMON_TEST_HOLD";
    const HOLDER: &str = "windows::memory_holder_helper";
    const COMMITTER: &str = "windows::commit_helper";
    const SPIKE_MB: u64 = 400;

    /// Not a test: a child of [`memory_holder_helper`] that commits
    /// `ALLOT_DAEMON_TEST_COMMIT_MB` and exits at once.
    #[test]
    #[ignore = "helper process for the lease memory test"]
    fn commit_helper() {
        if let Some(mb) = env::var(COMMIT_VAR)
            .ok()
            .and_then(|mb| mb.parse::<usize>().ok())
        {
            drop(std::hint::black_box(vec![0_u8; mb << 20]));
        }
    }

    /// Not a test: a stand-in `claude.exe`. For each number read from stdin it runs a child
    /// that commits that many MB, and says `done`.
    #[test]
    #[ignore = "helper process for the lease memory test"]
    fn memory_holder_helper() {
        if env::var(HOLD_VAR).is_err() {
            return;
        }
        for line in BufReader::new(std::io::stdin()).lines() {
            Command::new(env::current_exe().unwrap())
                .args([COMMITTER, "--exact", "--ignored"])
                .env(COMMIT_VAR, line.unwrap())
                .env_remove(HOLD_VAR)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            println!("done");
            std::io::stdout().flush().unwrap();
        }
    }

    /// The only process the daemon under test may put in a job: a child of this test.
    struct StandIn {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: Lines<BufReader<ChildStdout>>,
        start_time: u64,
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
            let raw = SystemSampler::new().unwrap().sample().unwrap();
            let listed = raw.processes.iter().find(|p| p.pid == child.id());
            let start_time = listed.expect("the stand-in runs").start_time;
            Self {
                child,
                stdin,
                lines,
                start_time,
            }
        }

        fn holder(&self) -> Holder {
            Holder {
                session: SessionKey("carol".into()),
                pid: self.child.id(),
                pid_start_time: self.start_time,
            }
        }

        /// Runs a child that commits `mb` and has exited when this returns.
        fn run_child(&mut self, mb: u64) {
            writeln!(self.stdin.as_mut().unwrap(), "{mb}").unwrap();
            let done = self
                .lines
                .by_ref()
                .map_while(Result::ok)
                .any(|line| line.trim() == "done");
            assert!(done, "the stand-in never ran its child");
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            drop(self.stdin.take());
            let _ = self.lines.by_ref().count();
            let _ = self.child.wait();
        }
    }

    /// A daemon measuring lease jobs, with `stand_in` registered and listed as its sampler
    /// would list a holder in its own strict job.
    async fn measuring(holder: &Holder) -> Daemon {
        let mut config = Config::default();
        config.windows.lease_peaks = true;
        let daemon = Daemon::start_with(config, |_| {}).await;
        {
            let mut listed = common::process(holder.pid, holder.pid_start_time);
            listed.job = Some((holder.pid, holder.pid_start_time));
            daemon.machine.lock().unwrap().processes.push(listed);
        }
        let registration = RegisterSessionRequest {
            holder: holder.clone(),
        };
        send(daemon.post("/sessions").json(&registration)).await;
        daemon.wait_for_samples_after(now_ms(), 2).await;
        daemon
    }

    #[tokio::test]
    async fn test_lease_peak_is_incomplete_once_the_session_grows_outside_the_job() {
        const OUTSIDE_PID: u32 = 7_575;
        let stand_in = StandIn::start();
        let holder = stand_in.holder();
        let daemon = measuring(&holder).await;
        acquire(&daemon, holder.clone()).await;
        assert!(memory(&daemon).await.complete);

        // A child of the holder that the lease's job does not hold, as a shell started before
        // the grant and what it runs.
        {
            let mut outside = common::process(OUTSIDE_PID, holder.pid_start_time);
            outside.parent_pid = Some(holder.pid);
            outside.usage.ram_mb = 2_000;
            daemon.machine.lock().unwrap().processes.push(outside);
        }
        // Two samples: one to see it, a second to know it did not exit before the job was read.
        let measured = memory(&daemon).await;
        assert!(
            !measured.complete && !measured.whole_session,
            "{measured:?}"
        );
    }

    #[tokio::test]
    async fn test_lease_job_peak_reaches_the_panels_and_history_and_a_restart_ends_it() {
        let mut stand_in = StandIn::start();
        let holder = stand_in.holder();
        let daemon = measuring(&holder).await;

        let lease = acquire(&daemon, holder.clone()).await.lease;
        stand_in.run_child(SPIKE_MB);
        let measured = memory(&daemon).await;
        assert!(measured.peak_mb >= SPIKE_MB, "{measured:?}");
        assert!(measured.current_mb < SPIKE_MB / 2, "{measured:?}");
        assert!(measured.complete && !measured.whole_session, "{measured:?}");

        release(&daemon, lease.id, "carol").await;
        let stored = last_run(&daemon).lease_peak_ram_mb;
        assert!(stored.is_some_and(|mb| mb >= SPIKE_MB), "{stored:?}");

        acquire(&daemon, holder).await;
        assert!(memory(&daemon).await.complete);
        let daemon = daemon.restart().await;
        let restored = memory(&daemon).await;
        assert!(!restored.complete, "{restored:?}");
    }
}
