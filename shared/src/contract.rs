//! Golden files for the desktop apps: the JSON Schemas of [`UiState`], of the kill, remove and
//! answer requests and responses, of [`SettingsSpec`], of the [`StopRecord`] file and of the settings routes'
//! requests and responses, one fixture per flyout scenario and response shape plus the full
//! settings spec and a stop record, kept in `contract/` at the repository root, and the types
//! generated from the schemas: C# in the
//! tray's logic library, a Swift package and a JavaScript module with JSDoc types in
//! `contract/`. The other responses `allot --json` prints get schemas there too.
//!
//! The tests fail when a file no longer matches the types. Rerun them with
//! `ALLOT_UPDATE_CONTRACT=1` to rewrite the files, then review the diff.

mod csharp;
mod schema;
mod swift;
mod typescript;

use std::{env, fs, path::PathBuf};

use schemars::{Schema, generate::SchemaSettings};
use serde::Serialize;

use crate::{
    api::{
        AnswerRequest, AnswerResponse, BenchmarkProgress, ClassifyRequest, HealthResponse,
        JobSummary, KillResponse, KilledProcess, PreviewRequest, RemoveResponse, ResizeAnswer,
        RunStats, SettingsPatch, SettingsRefusal, SettingsState, ShutdownRequest, UnkilledProcess,
        Verdict,
    },
    config::{Config, FieldError, HeavyRule, ResizePin},
    config_write::{Change, Revision},
    explain::{
        ClassSize, CommandKind, CommandResult, CommandTest, FitPreview, Fits, KeptFree, Shell,
        SizeFit,
    },
    settings::{SettingValue, SettingsSpec},
    stop::{StopRecord, StoppedBy},
    types::{
        Accuracy, AutomaticCall, BoundProcess, DriveUsage, EndCause, EnforcedLimits, GapCause,
        Holder, IsolationKind, JobClass, JobProfile, JobRun, Lease, LeaseBinding, LeaseId,
        LeaseIsolation, LeaseKind, LeaseMemory, LeaseResize, LeaseState, MeasurementGap,
        NoiseReport, NoticeId, ResizeCause, ResizeHold, ResourceUsage, SessionKey,
    },
    ui::{
        ActiveJob, CpuMeter, EndedLease, GpuMeter, HostProcess, JobProcess, Meters, Notice,
        NoticeKind, NoticeLease, QueuedJob, RamMeter, RecentRun, SessionNotice, UiSession, UiState,
        UnleasedLoad,
    },
    update::{AnnounceRequest, UpdateState, UpdateStatus},
};

const UPDATE_VAR: &str = "ALLOT_UPDATE_CONTRACT";
const SCHEMA_FILE: &str = "contract/ui-state.schema.json";
const KILL_SCHEMA_FILE: &str = "contract/kill-response.schema.json";
const REMOVE_SCHEMA_FILE: &str = "contract/remove-response.schema.json";
const ANSWER_REQUEST_SCHEMA_FILE: &str = "contract/answer-request.schema.json";
const ANSWER_RESPONSE_SCHEMA_FILE: &str = "contract/answer-response.schema.json";
const SETTINGS_SCHEMA_FILE: &str = "contract/settings-spec.schema.json";
const SETTINGS_FIXTURE_FILE: &str = "contract/fixtures/settings-spec.json";
const STOP_SCHEMA_FILE: &str = "contract/stop-record.schema.json";
const STOP_FIXTURE_FILE: &str = "contract/fixtures/stop-record.json";
const SETTINGS_STATE_SCHEMA_FILE: &str = "contract/settings-state.schema.json";
const SETTINGS_PATCH_SCHEMA_FILE: &str = "contract/settings-patch.schema.json";
const PREVIEW_REQUEST_SCHEMA_FILE: &str = "contract/preview-request.schema.json";
const FIT_PREVIEW_SCHEMA_FILE: &str = "contract/fit-preview.schema.json";
const CLASSIFY_REQUEST_SCHEMA_FILE: &str = "contract/classify-request.schema.json";
const COMMAND_TEST_SCHEMA_FILE: &str = "contract/command-test.schema.json";
const SETTINGS_REFUSAL_SCHEMA_FILE: &str = "contract/settings-refusal.schema.json";
const SHUTDOWN_REQUEST_SCHEMA_FILE: &str = "contract/shutdown-request.schema.json";
const ANNOUNCE_REQUEST_SCHEMA_FILE: &str = "contract/announce-request.schema.json";
const LEASES_SCHEMA_FILE: &str = "contract/leases.schema.json";
const JOBS_SCHEMA_FILE: &str = "contract/job-summaries.schema.json";
const RUNS_SCHEMA_FILE: &str = "contract/job-runs.schema.json";
const HEALTH_SCHEMA_FILE: &str = "contract/health-response.schema.json";
const CSHARP_FILE: &str = "tray/src/Allot.Tray.Core/Contract/UiState.g.cs";
const SWIFT_FILE: &str = "contract/swift/Sources/AllotContract/Contract.g.swift";
const TYPESCRIPT_FILE: &str = "contract/typescript/contract.g.mjs";

// 2026-10-24 06:52 UTC; every scenario is built relative to it.
const NOW_MS: i64 = 1_792_824_720_000;
const MINUTE_MS: i64 = 60_000;

const CLAUDE_CODE_DESKTOP_EXE: &str =
    r"C:\Users\Mehran\AppData\Roaming\Claude\claude-code\2.1.0\claude.exe";
const CLAUDE_DESKTOP_EXE: &str =
    r"C:\Program Files\WindowsApps\Claude_1.0.0.0_x64__pzs8sxrjxfjjc\app\claude.exe";

const TRAINER: &str = "b81d44f0-5a3e-4d2b-9c61-0e7f2a9d3c15";
const APP: &str = "3f2a9c1e-77b0-4f6e-a2d8-5c9e1b4f7a02";
const IDLE: &str = "7c19e2aa-0d4b-4c8f-b3e5-9a6f2d1c8e47";

fn repo_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Compares `actual` with the committed file at `relative` to the repository root, or rewrites
/// the file when updating.
fn assert_matches_file(relative: &str, actual: &str) {
    let path = repo_dir().join(relative);
    if env::var_os(UPDATE_VAR).is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}; rerun with {UPDATE_VAR}=1 to create it",
            path.display()
        )
    });
    assert!(
        expected == actual,
        "{} is out of date; rerun with {UPDATE_VAR}=1 and review the diff",
        path.display()
    );
}

fn pretty_json<T: Serialize>(value: &T) -> String {
    let mut json = serde_json::to_string_pretty(value).unwrap();
    json.push('\n');
    json
}

// When every scenario's lease holder started, in seconds since the Unix epoch.
const HOLDER_STARTED: u64 = 1_792_820_000;

fn holder(session: &str, pid: u32) -> Holder {
    Holder {
        session: SessionKey(session.into()),
        pid,
        pid_start_time: HOLDER_STARTED,
    }
}

/// A process of a host chain that started `ago_secs` before the holder.
fn host(pid: u32, name: &str, exe: Option<&str>, ago_secs: u64) -> HostProcess {
    HostProcess {
        pid,
        start_time: HOLDER_STARTED - ago_secs,
        name: name.into(),
        exe: exe.map(Into::into),
    }
}

fn profile(cores: f32, ram_mb: u64, gpu_pct: f32, vram_mb: u64, est_secs: u64) -> JobProfile {
    JobProfile {
        cores,
        ram_mb,
        gpu_pct,
        vram_mb,
        est_secs,
    }
}

fn usage(cores: f32, ram_mb: u64, gpu_pct: f32, vram_mb: u64) -> ResourceUsage {
    ResourceUsage {
        cores,
        ram_mb,
        gpu_pct,
        vram_mb,
    }
}

/// An active `cpu_heavy` lease granted `granted_ago_ms` before [`NOW_MS`].
fn active_lease(id: i64, holder: Holder, label: &str, cwd: &str, granted_ago_ms: i64) -> Lease {
    let granted_at_ms = NOW_MS - granted_ago_ms;
    Lease {
        id: LeaseId(id),
        holder,
        kind: LeaseKind::Normal,
        state: LeaseState::Active,
        class: Some(JobClass::CpuHeavy),
        profile: profile(8.0, 4096, 0.0, 0, 300),
        label: label.into(),
        cwd: cwd.into(),
        requested_at_ms: granted_at_ms - 1_500,
        granted_at_ms: Some(granted_at_ms),
        ended_at_ms: None,
        expires_at_ms: NOW_MS + 45_000,
        end_cause: None,
        bindings: Vec::new(),
        asked_cores: Some(8.0),
        asked_ram_mb: Some(4096),
        min_cores: Some(4.0),
        min_ram_mb: None,
        declared_cores: None,
        resizes: Vec::new(),
        resize_hold: None,
        isolation: None,
        automatic: None,
    }
}

/// A queued lease requested `waited_ms` before [`NOW_MS`].
fn queued_lease(id: i64, holder: Holder, label: &str, cwd: &str, waited_ms: i64) -> Lease {
    Lease {
        state: LeaseState::Queued,
        requested_at_ms: NOW_MS - waited_ms,
        granted_at_ms: None,
        ..active_lease(id, holder, label, cwd, 0)
    }
}

/// The memory of a lease with a job or cgroup of its own.
fn own_memory(current_mb: u64, peak_mb: u64, complete: bool) -> LeaseMemory {
    LeaseMemory {
        current_mb,
        peak_mb,
        complete,
        whole_session: false,
    }
}

/// The memory of a lease that follows its session, as on macOS.
fn session_memory(current_mb: u64, peak_mb: u64) -> LeaseMemory {
    LeaseMemory {
        current_mb,
        peak_mb,
        complete: false,
        whole_session: true,
    }
}

fn waiting(reasons: &[&str], wait_estimate_secs: Option<u64>) -> Verdict {
    Verdict {
        fits: false,
        reasons: reasons.iter().map(|reason| (*reason).to_owned()).collect(),
        wait_estimate_secs,
        benchmark: None,
    }
}

fn service() -> HealthResponse {
    HealthResponse {
        version: "0.2.0".into(),
        pid: 58_260,
        uptime_secs: 7_380,
        config_error: None,
    }
}

/// What allotd 0.2.0 knows before any check has finished.
fn update_status(state: UpdateState) -> UpdateStatus {
    UpdateStatus {
        installed: "0.2.0".into(),
        state,
        latest: None,
        checked_at_ms: None,
        release_url: None,
        reason: None,
        notes: Vec::new(),
        announce: None,
    }
}

/// allotd 0.2.0 after a check `checked_ago_ms` before [`NOW_MS`] found release 0.3.0.
fn found_update(state: UpdateState, checked_ago_ms: i64) -> UpdateStatus {
    UpdateStatus {
        latest: Some("0.3.0".into()),
        checked_at_ms: Some(NOW_MS - checked_ago_ms),
        release_url: Some("https://github.com/meh7an/allot/releases/tag/v0.3.0".into()),
        ..update_status(state)
    }
}

fn session(key: &str, cwd: Option<&str>, usage: ResourceUsage) -> UiSession {
    UiSession {
        session: SessionKey(key.into()),
        cwd: cwd.map(Into::into),
        cwd_openable: cwd.is_some_and(|cwd| !cwd.is_empty()),
        usage,
        unleased: None,
        gaps: Vec::new(),
    }
}

fn drive(name: &str, total_mb: u64, used_mb: u64, read: u64, write: u64) -> DriveUsage {
    DriveUsage {
        name: name.into(),
        total_mb,
        used_mb,
        read_bytes_per_sec: read,
        write_bytes_per_sec: write,
    }
}

fn meters(usage_pct: f32, reserved_cores: f32, reserved_mb: u64, gpus: Vec<GpuMeter>) -> Meters {
    Meters {
        headroom_pct: 15.0,
        cpu: CpuMeter {
            logical_cores: 16,
            usage_pct,
            history_pct: vec![48.5, 52.0, 61.25, 64.0, 58.75, 63.5, usage_pct],
            reserved_cores,
        },
        ram: RamMeter {
            total_mb: 32_768,
            used_mb: 22_938,
            reserved_mb,
        },
        gpus,
        drives: vec![
            drive("C:", 975_872, 626_688, 44_040_192, 8_388_608),
            drive("E:", 1_907_712, 1_258_291, 0, 0),
        ],
    }
}

fn rtx(busiest_pct: f32, reserved_pct: f32, reserved_vram_mb: u64) -> GpuMeter {
    GpuMeter {
        name: "NVIDIA GeForce RTX 2080 Ti".into(),
        busiest_pct,
        vram_used_mb: 6_656,
        vram_total_mb: Some(11_264),
        reserved_pct,
        reserved_vram_mb,
        unified_memory: false,
        process_load: Accuracy::Exact,
    }
}

/// Two running jobs (one bound, one shown by its busiest process), two waiting requests
/// (estimate known and unknown), an idle session, and a kill Claude has not heard about yet.
pub(crate) fn busy() -> UiState {
    let build = active_lease(
        41,
        holder(APP, 18_240),
        "cargo build --release",
        r"E:\work\app",
        186_000,
    );
    // Lowered at its first check, then grown back to the cores it asked for.
    let train = Lease {
        class: Some(JobClass::GpuHeavy),
        profile: profile(2.0, 4096, 80.0, 4096, 1_800),
        asked_cores: Some(2.0),
        min_cores: Some(1.0),
        min_ram_mb: Some(2_048),
        declared_cores: None,
        resizes: vec![
            LeaseResize {
                at_ms: NOW_MS - 600_000,
                from_cores: 2.0,
                to_cores: 1.5,
                cause: ResizeCause::MeasuredBelow,
                measured_cores: Some(1.1),
                from_ram_mb: Some(4_096),
                to_ram_mb: Some(3_072),
                measured_ram_mb: Some(2_300),
            },
            LeaseResize {
                at_ms: NOW_MS - 360_000,
                from_cores: 1.5,
                to_cores: 2.0,
                cause: ResizeCause::MeasuredAbove,
                measured_cores: Some(1.9),
                from_ram_mb: Some(3_072),
                to_ram_mb: Some(4_096),
                measured_ram_mb: Some(3_400),
            },
        ],
        ..active_lease(
            42,
            holder(TRAINER, 22_016),
            "python train.py --epochs 40",
            r"E:\work\ml-trainer",
            900_000,
        )
    };
    let npm = Lease {
        class: Some(JobClass::Light),
        profile: profile(1.0, 1024, 0.0, 0, 120),
        asked_cores: Some(1.0),
        asked_ram_mb: Some(1024),
        min_cores: Some(1.0),
        declared_cores: None,
        ..queued_lease(
            43,
            holder(TRAINER, 22_016),
            "npm test",
            r"E:\work\ml-trainer",
            42_000,
        )
    };
    let test = Lease {
        class: None,
        profile: profile(12.0, 8192, 0.0, 0, 240),
        asked_cores: Some(12.0),
        asked_ram_mb: Some(8192),
        min_cores: Some(6.0),
        declared_cores: None,
        ..queued_lease(
            44,
            holder(APP, 18_240),
            "cargo test --workspace",
            r"E:\work\app",
            18_000,
        )
    };
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 3 * 24 * 60 * MINUTE_MS),
        sessions: vec![
            session(
                TRAINER,
                Some(r"E:\work\ml-trainer"),
                usage(2.5, 6_144, 78.0, 4_352),
            ),
            session(APP, Some(r"E:\work\app"), usage(7.75, 2_970, 0.0, 0)),
            session(IDLE, None, usage(0.25, 512, 0.0, 0)),
        ],
        active: vec![
            ActiveJob {
                lease: train,
                process: Some(JobProcess {
                    pid: 30_412,
                    name: "python.exe".into(),
                    exe: None,
                    bound: false,
                }),
                quiet_at_start: None,
                memory: Some(own_memory(21_480, 24_100, true)),
                host_chain: vec![
                    host(22_016, "claude.exe", Some(CLAUDE_CODE_DESKTOP_EXE), 0),
                    host(21_904, "claude.exe", Some(CLAUDE_DESKTOP_EXE), 40),
                    host(21_880, "claude.exe", Some(CLAUDE_DESKTOP_EXE), 42),
                ],
            },
            ActiveJob {
                lease: build,
                process: Some(JobProcess {
                    pid: 18_244,
                    name: "cargo.exe".into(),
                    exe: Some(r"C:\Users\Mehran\.cargo\bin\cargo.exe".into()),
                    bound: true,
                }),
                quiet_at_start: None,
                memory: Some(own_memory(3_180, 9_280, false)),
                host_chain: vec![
                    host(
                        18_240,
                        "claude.exe",
                        Some(r"C:\Users\Mehran\.local\bin\claude.exe"),
                        0,
                    ),
                    host(
                        18_112,
                        "pwsh.exe",
                        Some(r"C:\Program Files\PowerShell\7\pwsh.exe"),
                        95,
                    ),
                    host(9_880, "WindowsTerminal.exe", None, 3_600),
                    host(
                        6_412,
                        "explorer.exe",
                        Some(r"C:\Windows\explorer.exe"),
                        86_400,
                    ),
                ],
            },
        ],
        queue: vec![
            QueuedJob {
                lease: npm,
                position: 1,
                verdict: waiting(
                    &["CPU: 1 core requested, 0.4 free after headroom"],
                    Some(120),
                ),
            },
            QueuedJob {
                lease: test,
                position: 2,
                verdict: waiting(
                    &[
                        "CPU: 12 cores requested, 0.4 free after headroom",
                        "1 lease(s) queued ahead",
                    ],
                    None,
                ),
            },
        ],
        meters: meters(64.0, 10.0, 8_192, vec![rtx(78.0, 80.0, 4_096)]),
        recent: Vec::new(),
        notices: vec![Notice {
            lease_id: LeaseId(39),
            session: SessionKey(APP.into()),
            cause: EndCause::Killed,
            command: "cargo clippy --workspace".into(),
            tool_use_id: Some("toolu_01FixtureBusyNotice".into()),
            ended_at_ms: NOW_MS - 20_000,
            delivered_at_ms: None,
        }],
        session_notices: vec![
            SessionNotice {
                id: NoticeId(12),
                session: SessionKey(IDLE.into()),
                kind: NoticeKind::UnleasedLoad,
                at_ms: NOW_MS - 5_000,
                delivered_at_ms: None,
                lease: None,
                load: Some(UnleasedLoad {
                    since_ms: NOW_MS - 65_000,
                    cores: 3.5,
                    busiest: Some(JobProcess {
                        pid: 30_412,
                        name: "python.exe".into(),
                        exe: Some(r"C:\Python315\python.exe".into()),
                        bound: false,
                    }),
                }),
                resize: None,
            },
            SessionNotice {
                id: NoticeId(11),
                session: SessionKey(APP.into()),
                kind: NoticeKind::Killed,
                at_ms: NOW_MS - 20_000,
                delivered_at_ms: None,
                lease: Some(NoticeLease {
                    lease_id: LeaseId(39),
                    command: "cargo clippy --workspace".into(),
                    tool_use_id: Some("toolu_01FixtureBusyNotice".into()),
                }),
                load: None,
                resize: None,
            },
        ],
        ended: vec![
            EndedLease {
                lease_id: LeaseId(40),
                session: SessionKey(TRAINER.into()),
                command: "ruff check .".into(),
                cause: EndCause::Released,
                reason: "released by holder".into(),
                granted_at_ms: Some(NOW_MS - 14_000),
                ended_at_ms: NOW_MS - 2_000,
            },
            EndedLease {
                lease_id: LeaseId(39),
                session: SessionKey(APP.into()),
                command: "cargo clippy --workspace".into(),
                cause: EndCause::Killed,
                reason: "the user stopped this job in Allot".into(),
                granted_at_ms: Some(NOW_MS - 95_000),
                ended_at_ms: NOW_MS - 20_000,
            },
        ],
        update: Some(UpdateStatus {
            announce: Some("0.3.0".into()),
            ..found_update(UpdateState::Available, 3 * 60 * MINUTE_MS)
        }),
    }
}

/// A benchmark measuring background load before it runs alone, a job queued behind it, and a
/// second GPU.
fn benchmark() -> UiState {
    let bench = Lease {
        kind: LeaseKind::BenchmarkExclusive,
        profile: profile(16.0, 4096, 0.0, 0, 120),
        asked_cores: Some(16.0),
        min_cores: Some(16.0),
        declared_cores: None,
        ..queued_lease(
            51,
            holder(APP, 18_240),
            "cargo bench --bench parser",
            r"E:\work\app",
            72_000,
        )
    };
    let after = queued_lease(
        52,
        holder(TRAINER, 22_016),
        "cargo build",
        r"E:\work\tools",
        30_000,
    );
    let integrated = GpuMeter {
        name: "Intel(R) UHD Graphics 770".into(),
        busiest_pct: 3.0,
        vram_used_mb: 0,
        vram_total_mb: None,
        reserved_pct: 0.0,
        reserved_vram_mb: 0,
        unified_memory: false,
        process_load: Accuracy::Exact,
    };
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 3 * 24 * 60 * MINUTE_MS),
        sessions: vec![
            session(APP, Some(r"E:\work\app"), usage(0.5, 1_024, 0.0, 0)),
            session(TRAINER, Some(r"E:\work\tools"), usage(0.25, 768, 0.0, 0)),
        ],
        active: Vec::new(),
        queue: vec![
            QueuedJob {
                lease: bench,
                position: 1,
                verdict: Verdict {
                    benchmark: Some(BenchmarkProgress::Measuring {
                        measured_secs: 6,
                        needed_secs: 10,
                        cpu_avg_pct: 3.0,
                        gpu_avg_pct: 0.5,
                    }),
                    ..waiting(&["benchmark: measuring background load (6 of 10 s)"], None)
                },
            },
            QueuedJob {
                lease: after,
                position: 2,
                verdict: waiting(&["1 lease(s) queued ahead"], None),
            },
        ],
        meters: meters(3.5, 0.0, 0, vec![rtx(1.0, 0.0, 0), integrated]),
        recent: Vec::new(),
        notices: Vec::new(),
        session_notices: Vec::new(),
        ended: Vec::new(),
        update: Some(found_update(UpdateState::Installing, 3 * 60 * MINUTE_MS)),
    }
}

fn recent_run(
    id: i64,
    session: &str,
    command: &str,
    ended_ago_ms: i64,
    end_cause: EndCause,
) -> RecentRun {
    let ended_at_ms = NOW_MS - ended_ago_ms;
    RecentRun {
        lease_id: Some(LeaseId(id)),
        session: Some(SessionKey(session.into())),
        command: command.into(),
        cwd: r"E:\work\app".into(),
        cwd_openable: true,
        declared: profile(8.0, 4096, 0.0, 0, 300),
        started_at_ms: ended_at_ms - 292_000,
        ended_at_ms,
        end_cause: Some(end_cause),
        noise: None,
        stats: None,
    }
}

/// Statistics of `runs` runs that each used `profile`.
fn same_runs(runs: u32, profile: JobProfile) -> RunStats {
    RunStats {
        runs,
        median: profile,
        p90: profile,
        max: profile,
    }
}

/// No jobs: idle sessions and recently finished runs: two with their job's statistics, one of
/// those killed, a benchmark that was granted without quiet, and one recorded before sessions
/// and causes were.
fn idle() -> UiState {
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 3 * 24 * 60 * MINUTE_MS),
        sessions: vec![
            session(APP, Some(r"E:\work\app"), usage(0.25, 640, 0.0, 0)),
            session(TRAINER, None, usage(0.0, 512, 0.0, 0)),
        ],
        active: Vec::new(),
        queue: Vec::new(),
        meters: meters(4.0, 0.0, 0, vec![rtx(1.0, 0.0, 0)]),
        recent: vec![
            RecentRun {
                stats: Some(RunStats {
                    runs: 12,
                    median: profile(2.1, 1229, 0.0, 0, 190),
                    p90: profile(3.0, 1843, 0.0, 0, 260),
                    max: profile(3.4, 2048, 0.0, 0, 292),
                }),
                ..recent_run(
                    41,
                    APP,
                    "cargo build --release",
                    4 * MINUTE_MS,
                    EndCause::Released,
                )
            },
            RecentRun {
                stats: Some(same_runs(1, profile(0.85, 640, 0.0, 0, 41))),
                ..recent_run(
                    39,
                    APP,
                    "cargo clippy --workspace",
                    9 * MINUTE_MS,
                    EndCause::Killed,
                )
            },
            RecentRun {
                declared: profile(16.0, 4096, 0.0, 0, 120),
                noise: Some(NoiseReport {
                    avg_cpu_pct: 1.75,
                    peak_cpu_pct: 6.25,
                    avg_gpu_pct: 0.0,
                    peak_gpu_pct: 0.5,
                    quiet_at_start: false,
                }),
                ..recent_run(
                    37,
                    TRAINER,
                    "cargo bench --bench parser",
                    25 * MINUTE_MS,
                    EndCause::Released,
                )
            },
            RecentRun {
                lease_id: None,
                session: None,
                end_cause: None,
                ..recent_run(
                    12,
                    APP,
                    "cargo test",
                    3 * 60 * MINUTE_MS,
                    EndCause::Released,
                )
            },
        ],
        notices: vec![Notice {
            lease_id: LeaseId(39),
            session: SessionKey(APP.into()),
            cause: EndCause::Killed,
            command: "cargo clippy --workspace".into(),
            tool_use_id: None,
            ended_at_ms: NOW_MS - 9 * MINUTE_MS,
            delivered_at_ms: Some(NOW_MS - 8 * MINUTE_MS),
        }],
        session_notices: vec![SessionNotice {
            id: NoticeId(11),
            session: SessionKey(APP.into()),
            kind: NoticeKind::Killed,
            at_ms: NOW_MS - 9 * MINUTE_MS,
            delivered_at_ms: Some(NOW_MS - 8 * MINUTE_MS),
            lease: Some(NoticeLease {
                lease_id: LeaseId(39),
                command: "cargo clippy --workspace".into(),
                tool_use_id: None,
            }),
            load: None,
            resize: None,
        }],
        ended: Vec::new(),
        update: Some(UpdateStatus {
            latest: Some("0.2.0".into()),
            checked_at_ms: Some(NOW_MS - 40 * MINUTE_MS),
            release_url: Some("https://github.com/meh7an/allot/releases/tag/v0.2.0".into()),
            ..update_status(UpdateState::UpToDate)
        }),
    }
}

/// A fresh install: no session has ever registered, no GPU, and no drive data yet.
fn first_run() -> UiState {
    let mut meters = meters(2.5, 0.0, 0, Vec::new());
    meters.cpu.history_pct = vec![2.5];
    meters.drives.clear();
    UiState {
        generated_at_ms: NOW_MS,
        service: HealthResponse {
            uptime_secs: 4,
            ..service()
        },
        first_session_at_ms: None,
        sessions: Vec::new(),
        active: Vec::new(),
        queue: Vec::new(),
        meters,
        recent: Vec::new(),
        notices: Vec::new(),
        session_notices: Vec::new(),
        ended: Vec::new(),
        update: Some(update_status(UpdateState::Unchecked)),
    }
}

/// A Linux desktop: a build in its own cgroup scope with caps, a training run followed as a
/// process tree where scopes were unavailable, a queued request, and drives by mount point.
fn linux() -> UiState {
    let build = Lease {
        isolation: Some(LeaseIsolation {
            kind: IsolationKind::Cgroup,
            scope: Some("allot-lease-61.scope".into()),
            limits: EnforcedLimits {
                cpu_cores: Some(8.0),
                memory_high_mb: Some(4096),
                memory_max_mb: None,
            },
        }),
        ..active_lease(
            61,
            holder(APP, 4_120),
            "cargo build --release",
            "/home/mehran/work/app",
            48_000,
        )
    };
    let train = Lease {
        class: Some(JobClass::GpuHeavy),
        profile: profile(2.0, 4096, 60.0, 2048, 1_800),
        asked_cores: Some(2.0),
        min_cores: Some(1.0),
        declared_cores: None,
        isolation: Some(LeaseIsolation {
            kind: IsolationKind::Tree,
            scope: None,
            limits: EnforcedLimits::default(),
        }),
        ..active_lease(
            62,
            holder(TRAINER, 4_388),
            "python train.py --epochs 40",
            "/home/mehran/work/ml-trainer",
            600_000,
        )
    };
    let test = queued_lease(
        63,
        holder(APP, 4_120),
        "cargo test --workspace",
        "/home/mehran/work/app",
        12_000,
    );
    let mut meters = meters(71.5, 10.0, 8_192, Vec::new());
    meters.gpus = vec![GpuMeter {
        name: "NVIDIA GeForce GTX 970".into(),
        busiest_pct: 57.0,
        vram_used_mb: 2_304,
        vram_total_mb: Some(4_096),
        reserved_pct: 60.0,
        reserved_vram_mb: 2_048,
        unified_memory: false,
        process_load: Accuracy::Exact,
    }];
    meters.drives = vec![
        drive("/", 102_400, 61_440, 12_582_912, 33_554_432),
        drive("/home", 819_200, 409_600, 0, 4_194_304),
    ];
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 2 * 60 * MINUTE_MS),
        sessions: vec![
            session(
                APP,
                Some("/home/mehran/work/app"),
                usage(7.5, 3_328, 0.0, 0),
            ),
            session(
                TRAINER,
                Some("/home/mehran/work/ml-trainer"),
                usage(1.75, 5_120, 55.0, 1_920),
            ),
        ],
        active: vec![
            ActiveJob {
                lease: train,
                process: Some(JobProcess {
                    pid: 4_502,
                    name: "python3".into(),
                    exe: Some("/usr/bin/python3.13".into()),
                    bound: true,
                }),
                quiet_at_start: None,
                memory: Some(own_memory(19_900, 22_310, true)),
                host_chain: vec![
                    host(4_388, "claude", Some("/home/mehran/.local/bin/claude"), 0),
                    host(4_300, "bash", Some("/usr/bin/bash"), 60),
                    host(4_290, "ptyxis-agent", Some("/usr/libexec/ptyxis-agent"), 61),
                    host(4_280, "ptyxis", Some("/usr/bin/ptyxis"), 62),
                    host(1_210, "systemd", Some("/usr/lib/systemd/systemd"), 7_200),
                ],
            },
            ActiveJob {
                lease: build,
                process: Some(JobProcess {
                    pid: 4_131,
                    name: "rustc".into(),
                    exe: Some("/home/mehran/.rustup/toolchains/stable/bin/rustc".into()),
                    bound: true,
                }),
                quiet_at_start: None,
                memory: Some(own_memory(2_140, 4_170, true)),
                host_chain: vec![
                    host(4_120, "claude", Some("/home/mehran/.local/bin/claude"), 0),
                    host(4_090, "bash", Some("/usr/bin/bash"), 30),
                    host(3_990, "konsole", Some("/usr/bin/konsole"), 900),
                ],
            },
        ],
        queue: vec![QueuedJob {
            lease: test,
            position: 1,
            verdict: waiting(&["cores: 8.0 requested, 3.6 free"], Some(252)),
        }],
        meters,
        recent: Vec::new(),
        notices: Vec::new(),
        session_notices: Vec::new(),
        ended: Vec::new(),
        update: Some(UpdateStatus {
            latest: Some("0.2.0".into()),
            checked_at_ms: Some(NOW_MS - 5 * MINUTE_MS),
            release_url: Some("https://github.com/meh7an/allot/releases/tag/v0.2.0".into()),
            notes: vec![
                "The GNOME Shell extension was updated to 0.2.0 and loads at your next login."
                    .into(),
            ],
            ..update_status(UpdateState::UpToDate)
        }),
    }
}

/// An Apple Silicon Mac: one GPU whose memory is RAM, with a training run's video memory
/// reserved out of it, estimated per-job GPU load, and a request waiting for shared memory.
fn macos() -> UiState {
    let train = Lease {
        class: Some(JobClass::GpuHeavy),
        profile: profile(2.0, 4096, 60.0, 8_192, 1_800),
        asked_cores: Some(2.0),
        min_cores: Some(1.0),
        declared_cores: None,
        isolation: Some(LeaseIsolation {
            kind: IsolationKind::Tree,
            scope: None,
            limits: EnforcedLimits::default(),
        }),
        ..active_lease(
            71,
            holder(TRAINER, 912),
            "python train.py --device mps",
            "/Users/mehran/work/ml-trainer",
            300_000,
        )
    };
    let render = Lease {
        class: Some(JobClass::Mixed),
        profile: profile(6.0, 8192, 50.0, 16_384, 600),
        asked_cores: Some(6.0),
        asked_ram_mb: Some(8192),
        min_cores: Some(3.0),
        declared_cores: None,
        ..queued_lease(
            72,
            holder(APP, 1_204),
            "blender -b scene.blend -a",
            "/Users/mehran/work/app",
            30_000,
        )
    };
    let mut meters = meters(38.0, 2.0, 4_096, Vec::new());
    meters.cpu.logical_cores = 14;
    meters.ram = RamMeter {
        total_mb: 36_864,
        used_mb: 24_576,
        reserved_mb: 4_096,
    };
    meters.gpus = vec![GpuMeter {
        name: "Apple M3 Max".into(),
        busiest_pct: 64.0,
        vram_used_mb: 9_216,
        vram_total_mb: None,
        reserved_pct: 60.0,
        reserved_vram_mb: 8_192,
        unified_memory: true,
        process_load: Accuracy::Estimated,
    }];
    meters.drives = vec![
        drive("/", 999_424, 614_400, 3_145_728, 1_048_576),
        drive("/Volumes/Backup", 1_907_712, 1_048_576, 0, 0),
    ];
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 24 * 60 * MINUTE_MS),
        sessions: vec![
            session(
                TRAINER,
                Some("/Users/mehran/work/ml-trainer"),
                usage(1.5, 3_584, 58.5, 0),
            ),
            session(
                APP,
                Some("/Users/mehran/work/app"),
                usage(0.25, 768, 0.0, 0),
            ),
        ],
        active: vec![ActiveJob {
            lease: train,
            process: Some(JobProcess {
                pid: 2_210,
                name: "python3.13".into(),
                exe: Some("/opt/homebrew/bin/python3.13".into()),
                bound: true,
            }),
            quiet_at_start: None,
            memory: Some(session_memory(14_200, 15_900)),
            host_chain: vec![
                host(912, "claude", Some("/Users/mehran/.local/bin/claude"), 0),
                host(880, "fish", Some("/opt/homebrew/bin/fish"), 120),
                host(870, "login", Some("/usr/bin/login"), 121),
                host(
                    860,
                    "iTermServer-3.7.9",
                    Some("/Users/mehran/Library/Application Support/iTerm2/iTermServer-3.7.9"),
                    122,
                ),
                host(
                    840,
                    "iTerm2",
                    Some("/Applications/iTerm.app/Contents/MacOS/iTerm2"),
                    3_000,
                ),
                host(1, "launchd", Some("/sbin/launchd"), 86_400),
            ],
        }],
        queue: vec![QueuedJob {
            lease: render,
            position: 1,
            verdict: waiting(
                &[
                    "RAM: 24576 MB requested (16384 MB of it video memory, which shares RAM), \
                     2560 MB free",
                ],
                Some(270),
            ),
        }],
        meters,
        recent: Vec::new(),
        notices: Vec::new(),
        session_notices: Vec::new(),
        ended: Vec::new(),
        update: Some(UpdateStatus {
            reason: Some("allot install exited with code 1".into()),
            ..found_update(UpdateState::InstallFailed, 12 * MINUTE_MS)
        }),
    }
}

fn scenarios() -> [(&'static str, UiState); 7] {
    [
        ("busy", busy()),
        ("benchmark", benchmark()),
        ("idle", idle()),
        ("first-run", first_run()),
        ("linux", linux()),
        ("macos", macos()),
        ("unleased", unleased()),
    ]
}

/// An unleased-load notice raised `at_ago_ms` before [`NOW_MS`] for a load that began
/// `since_ago_ms` before it.
fn unleased_notice(
    id: i64,
    key: &str,
    at_ago_ms: i64,
    since_ago_ms: i64,
    cores: f32,
    busiest: Option<JobProcess>,
    delivered: bool,
) -> SessionNotice {
    SessionNotice {
        id: NoticeId(id),
        session: SessionKey(key.into()),
        kind: NoticeKind::UnleasedLoad,
        at_ms: NOW_MS - at_ago_ms,
        delivered_at_ms: delivered.then_some(NOW_MS - at_ago_ms + 2_000),
        lease: None,
        load: Some(UnleasedLoad {
            since_ms: NOW_MS - since_ago_ms,
            cores,
            busiest,
        }),
        resize: None,
    }
}

/// Work with no lease: two sessions busy with no lease (one already told), a quiet session, and
/// a running build whose session's measurement may be missing load.
fn unleased() -> UiState {
    let train = unleased_notice(
        22,
        TRAINER,
        3 * MINUTE_MS,
        4 * MINUTE_MS,
        3.5,
        Some(JobProcess {
            pid: 30_412,
            name: "python.exe".into(),
            exe: Some(r"C:\Python315\python.exe".into()),
            bound: false,
        }),
        true,
    );
    let idle = unleased_notice(23, IDLE, 10_000, 70_000, 2.25, None, false);
    let mut build_session = session(APP, Some(r"E:\work\app"), usage(6.5, 2_048, 0.0, 0));
    build_session.gaps = vec![
        MeasurementGap {
            cause: GapCause::LeftJob,
            pid: Some(31_200),
            name: Some("pwsh.exe".into()),
        },
        MeasurementGap {
            cause: GapCause::Launcher,
            pid: Some(31_388),
            name: Some("wsl.exe".into()),
        },
    ];
    let mut train_session = session(
        TRAINER,
        Some(r"E:\work\ml-trainer"),
        usage(3.25, 5_120, 0.0, 0),
    );
    train_session.unleased = Some(train.clone());
    let mut idle_session = session(IDLE, None, usage(2.5, 768, 0.0, 0));
    idle_session.unleased = Some(idle.clone());
    let build = Lease {
        bindings: vec![LeaseBinding {
            tool_use_id: "toolu_01FixtureUnleasedBuild".into(),
            bound_at_ms: NOW_MS - 61_000,
            root: Some(BoundProcess {
                pid: 18_240,
                start_time: 1_792_824_658,
            }),
            guard: false,
            ended: false,
        }],
        ..active_lease(
            71,
            holder(APP, 18_200),
            "bash scripts/build.sh",
            r"E:\work\app",
            62_000,
        )
    };
    UiState {
        generated_at_ms: NOW_MS,
        service: service(),
        first_session_at_ms: Some(NOW_MS - 3 * 24 * 60 * MINUTE_MS),
        sessions: vec![build_session, train_session, idle_session],
        active: vec![ActiveJob {
            lease: build,
            process: Some(JobProcess {
                pid: 18_240,
                name: "bash.exe".into(),
                exe: None,
                bound: true,
            }),
            quiet_at_start: None,
            memory: None,
            host_chain: vec![host(
                18_200,
                "claude.exe",
                Some(r"C:\Users\Mehran\.local\bin\claude.exe"),
                0,
            )],
        }],
        queue: Vec::new(),
        meters: meters(48.0, 8.0, 4_096, vec![rtx(2.0, 0.0, 0)]),
        recent: Vec::new(),
        notices: Vec::new(),
        session_notices: vec![idle, train],
        ended: Vec::new(),
        update: Some(update_status(UpdateState::UpToDate)),
    }
}

/// The lease of a `cargo clippy` the user killed 20 s before [`NOW_MS`], bound to its shell.
fn killed_lease() -> Lease {
    Lease {
        state: LeaseState::Expired,
        ended_at_ms: Some(NOW_MS - 20_000),
        end_cause: Some(EndCause::Killed),
        bindings: vec![LeaseBinding {
            tool_use_id: "toolu_01Kq7ZpX3mV9".into(),
            bound_at_ms: NOW_MS - 95_000,
            root: Some(BoundProcess {
                pid: 31_020,
                start_time: 1_792_824_625,
            }),
            guard: false,
            ended: false,
        }],
        ..active_lease(
            39,
            holder(APP, 18_240),
            "cargo clippy --workspace",
            r"E:\work\app",
            95_000,
        )
    }
}

fn killed(pid: u32, name: &str) -> KilledProcess {
    KilledProcess {
        pid,
        name: name.into(),
    }
}

/// The bound tree of an automatic lease terminated with a nested session spared and one
/// process that refused, and an explicit lease that had no bound tree.
fn kill_scenarios() -> [(&'static str, KillResponse); 2] {
    // An automatic lease whose command was left running in the background.
    let tree = KillResponse {
        lease: Lease {
            automatic: Some(AutomaticCall {
                tool_use_id: "toolu_01Kq7ZpX3mV9".into(),
                background_task_id: Some("bgq7k2m1x".into()),
                agent_id: Some("a7f3c91d2e".into()),
            }),
            ..killed_lease()
        },
        terminated: vec![
            killed(31_020, "bash.exe"),
            killed(31_024, "bash.exe"),
            killed(31_032, "cargo.exe"),
            killed(31_077, "rustc.exe"),
        ],
        failed: vec![UnkilledProcess {
            pid: 31_090,
            name: "link.exe".into(),
            reason: "Access is denied. (0x80070005)".into(),
        }],
        spared: vec![UnkilledProcess {
            pid: 31_101,
            name: "claude.exe".into(),
            reason: "protected".into(),
        }],
        untouched_reason: None,
    };
    let untouched = KillResponse {
        lease: Lease {
            bindings: Vec::new(),
            ..killed_lease()
        },
        terminated: Vec::new(),
        failed: Vec::new(),
        spared: Vec::new(),
        untouched_reason: Some("the lease has no bound process tree".into()),
    };
    [("tree", tree), ("untouched", untouched)]
}

/// A queued `cargo test` the user removed at [`NOW_MS`].
fn remove_scenario() -> RemoveResponse {
    let queued = queued_lease(
        44,
        holder(APP, 18_240),
        "cargo test --workspace",
        r"E:\work\app",
        18_000,
    );
    RemoveResponse {
        lease: Lease {
            state: LeaseState::Expired,
            ended_at_ms: Some(NOW_MS),
            end_cause: Some(EndCause::Removed),
            ..queued
        },
    }
}

/// The user asked for more cores for the `cargo test` lowered from 12 to 6, and got 10 of
/// them; and pinned the job of a build at its asked cores, which it already held.
fn answer_scenarios() -> [(&'static str, AnswerResponse); 2] {
    let lowered = LeaseResize {
        at_ms: NOW_MS - 120_000,
        from_cores: 12.0,
        to_cores: 6.0,
        cause: ResizeCause::MeasuredBelow,
        measured_cores: Some(4.3),
        from_ram_mb: None,
        to_ram_mb: None,
        measured_ram_mb: None,
    };
    let more = LeaseResize {
        at_ms: NOW_MS,
        from_cores: 6.0,
        to_cores: 10.0,
        cause: ResizeCause::AskedMore,
        measured_cores: None,
        from_ram_mb: None,
        to_ram_mb: None,
        measured_ram_mb: None,
    };
    let test = Lease {
        profile: profile(10.0, 8192, 0.0, 0, 240),
        asked_cores: Some(12.0),
        asked_ram_mb: Some(8192),
        min_cores: Some(6.0),
        resizes: vec![lowered, more],
        resize_hold: Some(ResizeHold::Held),
        ..active_lease(
            44,
            holder(APP, 18_240),
            "cargo test --workspace",
            r"E:\work\app",
            600_000,
        )
    };
    let build = Lease {
        resize_hold: Some(ResizeHold::Pinned),
        ..active_lease(
            41,
            holder(APP, 18_240),
            "cargo build --release",
            r"E:\work\app",
            186_000,
        )
    };
    [
        (
            "more",
            AnswerResponse {
                lease: test,
                resize: Some(more),
                pin: None,
            },
        ),
        (
            "pin",
            AnswerResponse {
                lease: build,
                resize: None,
                pin: Some(ResizePin {
                    job: r"cargo build --release|e:\work\app".into(),
                    cores: 8.0,
                    ram_mb: Some(8_192),
                }),
            },
        ),
    ]
}

fn root_schema<T: schemars::JsonSchema>() -> Schema {
    SchemaSettings::draft07()
        .into_generator()
        .into_root_schema_for::<T>()
}

/// Every root the desktop apps decode or send, with its committed schema file; `UiState`
/// first.
fn contract_schemas() -> [(&'static str, Schema); 16] {
    [
        (SCHEMA_FILE, root_schema::<UiState>()),
        (KILL_SCHEMA_FILE, root_schema::<KillResponse>()),
        (REMOVE_SCHEMA_FILE, root_schema::<RemoveResponse>()),
        (ANSWER_REQUEST_SCHEMA_FILE, root_schema::<AnswerRequest>()),
        (ANSWER_RESPONSE_SCHEMA_FILE, root_schema::<AnswerResponse>()),
        (SETTINGS_SCHEMA_FILE, root_schema::<SettingsSpec>()),
        (STOP_SCHEMA_FILE, root_schema::<StopRecord>()),
        (SETTINGS_STATE_SCHEMA_FILE, root_schema::<SettingsState>()),
        (SETTINGS_PATCH_SCHEMA_FILE, root_schema::<SettingsPatch>()),
        (PREVIEW_REQUEST_SCHEMA_FILE, root_schema::<PreviewRequest>()),
        (FIT_PREVIEW_SCHEMA_FILE, root_schema::<FitPreview>()),
        (
            CLASSIFY_REQUEST_SCHEMA_FILE,
            root_schema::<ClassifyRequest>(),
        ),
        (COMMAND_TEST_SCHEMA_FILE, root_schema::<CommandTest>()),
        (
            SETTINGS_REFUSAL_SCHEMA_FILE,
            root_schema::<SettingsRefusal>(),
        ),
        (
            SHUTDOWN_REQUEST_SCHEMA_FILE,
            root_schema::<ShutdownRequest>(),
        ),
        (
            ANNOUNCE_REQUEST_SCHEMA_FILE,
            root_schema::<AnnounceRequest>(),
        ),
    ]
}

/// What `allot`'s `--json` prints besides [`UiState`] and the kill and remove responses: the
/// daemon's own responses, unchanged. No desktop app decodes these, so they get no generated
/// types.
fn cli_schemas() -> [(&'static str, Schema); 4] {
    [
        (LEASES_SCHEMA_FILE, root_schema::<Vec<Lease>>()),
        (JOBS_SCHEMA_FILE, root_schema::<Vec<JobSummary>>()),
        (RUNS_SCHEMA_FILE, root_schema::<Vec<JobRun>>()),
        (HEALTH_SCHEMA_FILE, root_schema::<HealthResponse>()),
    ]
}

#[test]
fn test_contract_schemas_match_committed_files() {
    for (file, schema) in contract_schemas().into_iter().chain(cli_schemas()) {
        assert_matches_file(file, &pretty_json(&schema));
    }
}

/// Compares the output of `emit` for the contract roots with the committed `file`.
fn assert_emitted_file(file: &str, emit: fn(&[&serde_json::Value]) -> String) {
    let schemas = contract_schemas();
    let roots: Vec<&serde_json::Value> = schemas
        .iter()
        .map(|(_, schema)| schema.as_value())
        .collect();
    assert_matches_file(file, &emit(&roots));
}

#[test]
fn test_csharp_types_match_committed_file() {
    assert_emitted_file(CSHARP_FILE, csharp::emit);
}

#[test]
fn test_swift_types_match_committed_file() {
    assert_emitted_file(SWIFT_FILE, swift::emit);
}

#[test]
fn test_typescript_module_matches_committed_file() {
    assert_emitted_file(TYPESCRIPT_FILE, typescript::emit);
}

#[test]
fn test_response_fixtures_match_committed_files() {
    for (name, response) in kill_scenarios() {
        assert_matches_file(
            &format!("contract/fixtures/kill-response-{name}.json"),
            &pretty_json(&response),
        );
    }
    assert_matches_file(
        "contract/fixtures/remove-response.json",
        &pretty_json(&remove_scenario()),
    );
    for (name, response) in answer_scenarios() {
        assert_fixture(&format!("answer-response-{name}"), &response);
    }
}

#[test]
fn test_settings_spec_fixture_matches_committed_file() {
    assert_matches_file(SETTINGS_FIXTURE_FILE, &pretty_json(&SettingsSpec::new()));
}

/// allotd stopped from a panel ten minutes before [`NOW_MS`].
fn stop_scenario() -> StopRecord {
    StopRecord {
        stopped_at_ms: NOW_MS - 10 * MINUTE_MS,
        by: StoppedBy::Panel,
    }
}

#[test]
fn test_stop_record_fixture_matches_committed_file() {
    assert_matches_file(STOP_FIXTURE_FILE, &pretty_json(&stop_scenario()));
}

/// The defaults with a few changes, among them a port allotd listens on only after a restart.
fn settings_state_scenario() -> SettingsState {
    let spec = SettingsSpec::new();
    let mut config = Config::default();
    config.daemon.port = 47_999;
    config.admission.headroom_pct = 15.0;
    config.classes.mixed.min_cores = Some(3.0);
    config.classes.mixed.min_ram_mb = Some(2_048);
    config.resize.pins = vec![ResizePin {
        job: r"cargo test --workspace|e:\work\app".into(),
        cores: 6.0,
        ram_mb: None,
    }];
    SettingsState {
        values: SettingValue::all(&spec, &config),
        spec,
        revision: Revision::of(b"[daemon]\nport = 47999\n"),
        file_error: None,
        listening_port: 47_823,
        pending_restart: vec!["daemon.port".into()],
    }
}

/// A refused value, and a file saved by hand since the panel read it.
fn refusal_scenarios() -> [(&'static str, SettingsRefusal); 2] {
    let problem = FieldError::new("admission.headroom_pct", "must be at least 0 and below 100");
    [
        (
            "invalid",
            SettingsRefusal {
                message: problem.to_string(),
                problems: vec![problem],
                revision: None,
            },
        ),
        (
            "conflict",
            SettingsRefusal {
                message: "config.toml changed since it was read".into(),
                problems: Vec::new(),
                revision: Some(Revision::of(b"[admission]\nheadroom_pct = 20\n")),
            },
        ),
    ]
}

/// A 16-core machine with an 8 GB GPU, one CPU-heavy lease running.
fn fit_preview_scenario() -> FitPreview {
    let fits = |full, shrunk| Fits {
        full,
        shrunk,
        more: false,
    };
    let size = |name: &str, min_cores, now, idle| SizeFit {
        name: name.into(),
        min_cores,
        min_ram_mb: None,
        now,
        idle,
    };
    let unlimited = Fits {
        full: 99,
        shrunk: 0,
        more: true,
    };
    FitPreview {
        classes: vec![
            size("light", 1.0, unlimited, unlimited),
            size("cpu_heavy", 4.0, fits(0, 1), fits(1, 1)),
            size("gpu_heavy", 1.0, fits(1, 0), fits(1, 0)),
            SizeFit {
                min_ram_mb: Some(2_048),
                ..size("mixed", 3.0, fits(0, 1), fits(1, 0))
            },
        ],
        presets: vec![
            size("cpu_small", 1.0, fits(2, 1), fits(6, 1)),
            size("low_impact", 0.25, fits(30, 0), fits(52, 0)),
        ],
        kept_free: KeptFree {
            cores: 2.5,
            total_cores: 16,
            ram_mb: 4_915.5,
            total_ram_mb: 32_768,
            gpu_pct: Some(15.0),
            vram_mb: Some(1_228.5),
            total_vram_mb: Some(8_192),
        },
        cpu_busy_pct: 42.5,
    }
}

/// A line with a heavy, a print-only and a light command.
fn command_test_scenario() -> CommandTest {
    let cpu_heavy = ClassSize {
        class: JobClass::CpuHeavy,
        profile: profile(8.0, 4096, 0.0, 0, 300),
        min_cores: 4.0,
    };
    let command = |command: &str, kind| CommandResult {
        command: command.into(),
        kind,
        rule_index: None,
        flag: None,
        size: None,
    };
    CommandTest {
        lease: Some(cpu_heavy),
        commands: vec![
            CommandResult {
                rule_index: Some(0),
                size: Some(cpu_heavy),
                ..command("cargo build --release", CommandKind::Heavy)
            },
            CommandResult {
                flag: Some("--help".into()),
                ..command("cargo test --help", CommandKind::PrintOnly)
            },
            command("cargo fmt", CommandKind::NotHeavy),
        ],
    }
}

/// Writes or checks the fixture `name`, and checks that it decodes back to `value`.
fn assert_fixture<T>(name: &str, value: &T)
where
    T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = pretty_json(value);
    assert_matches_file(&format!("contract/fixtures/{name}.json"), &json);
    assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{name}");
}

#[test]
fn test_settings_route_fixtures_match_committed_files() {
    assert_fixture("settings-state", &settings_state_scenario());
    for (name, refusal) in refusal_scenarios() {
        assert_fixture(&format!("settings-refusal-{name}"), &refusal);
    }
    assert_fixture("fit-preview", &fit_preview_scenario());
    assert_fixture("command-test", &command_test_scenario());
}

/// A burst of edits from a Settings window: one of every kind of change, so each panel's
/// encoding can be checked against it.
fn settings_patch_scenario() -> SettingsPatch {
    SettingsPatch {
        revision: Revision::of(b"[daemon]\nport = 47999\n"),
        changes: vec![
            Change::SetSwitch {
                key: "estimates.lower".into(),
                value: false,
            },
            Change::SetNumber {
                key: "admission.headroom_pct".into(),
                value: 20.5,
            },
            Change::SetList {
                key: "classifier.light_flags".into(),
                value: vec!["--help".into(), "--dry-run".into()],
            },
            Change::SetRules {
                rules: vec![HeavyRule {
                    program: "cargo".into(),
                    args: vec!["build".into(), "test".into()],
                    class: JobClass::CpuHeavy,
                }],
            },
            Change::SetRow {
                table: "presets".into(),
                name: "render".into(),
                profile: profile(6.0, 8192, 40.0, 4096, 900),
                min_cores: Some(2.0),
                min_ram_mb: Some(3_072),
            },
            Change::ResetRow {
                table: "presets".into(),
                name: "quick".into(),
            },
            Change::Reset {
                key: "daemon.port".into(),
            },
            Change::SetPins {
                pins: vec![ResizePin {
                    job: r"cargo test --workspace|e:\work\app".into(),
                    cores: 6.0,
                    ram_mb: None,
                }],
            },
        ],
    }
}

/// The requests the panels send besides a settings read: a burst of edits, a command test
/// against an unsaved rule list, and a Stop service.
#[test]
fn test_request_fixtures_match_committed_files() {
    assert_fixture("settings-patch", &settings_patch_scenario());
    assert_fixture(
        "classify-request",
        &ClassifyRequest {
            line: "cargo build --release && cargo fmt".into(),
            shell: Shell::PowerShell,
            changes: vec![Change::Reset {
                key: "classifier.rules".into(),
            }],
        },
    );
    assert_fixture(
        "shutdown-request",
        &ShutdownRequest {
            by: StoppedBy::Panel,
        },
    );
    assert_fixture(
        "announce-request",
        &AnnounceRequest {
            version: "0.3.0".into(),
        },
    );
    assert_fixture(
        "answer-request",
        &AnswerRequest {
            answer: ResizeAnswer::More,
            cores: Some(10.0),
            ram_mb: Some(10_240),
        },
    );
}

#[test]
fn test_ui_state_fixtures_match_committed_files() {
    for (name, state) in scenarios() {
        assert_matches_file(
            &format!("contract/fixtures/ui-state-{name}.json"),
            &pretty_json(&state),
        );
    }
}

#[test]
fn test_ui_state_fixtures_decode_to_their_scenarios() {
    for (name, state) in scenarios() {
        let json = pretty_json(&state);
        let parsed: UiState = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed, state,
            "scenario {name} changed in a JSON round trip"
        );
    }
}
