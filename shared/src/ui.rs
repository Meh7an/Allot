//! The tray flyout's view of the daemon, served whole by `GET /ui/state`.
//!
//! These types are the contract with the C# tray app: its types are generated from the JSON
//! Schema of [`UiState`], and the golden fixtures in `contract/` pin the wire shape.

use serde::{Deserialize, Serialize};

use crate::{
    api::{HealthResponse, RunStats, Verdict},
    types::{
        Accuracy, DriveUsage, EndCause, JobProfile, JobRun, Lease, LeaseId, LeaseMemory,
        LeaseResize, MeasurementGap, NoiseReport, NoticeId, ResourceUsage, SessionKey, is_default,
    },
    update::UpdateStatus,
};

/// Response of `GET /ui/state`: everything the flyout shows, in one poll.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiState {
    /// When the state was built, in milliseconds since the Unix epoch. Elapsed and waited
    /// times are measured against it, so they do not depend on the tray app's clock.
    pub generated_at_ms: i64,
    /// The daemon itself.
    pub service: HealthResponse,
    /// When a Claude session first registered with this install, or `None` when none ever
    /// has, which shows the first-run card.
    pub first_session_at_ms: Option<i64>,
    /// Every registered session, with or without leases.
    pub sessions: Vec<UiSession>,
    /// Active leases, oldest grant first.
    pub active: Vec<ActiveJob>,
    /// Queued leases, in queue order.
    pub queue: Vec<QueuedJob>,
    /// Machine meters for the Resources card.
    pub meters: Meters,
    /// Recently finished jobs, newest first.
    pub recent: Vec<RecentRun>,
    /// Kills and removals, with whether Claude has been told yet, for clients that know only
    /// these two kinds; [`UiState::session_notices`] carries every kind.
    pub notices: Vec<Notice>,
    /// Leases that ended in the last minute, however they ended, newest first, so the flyout
    /// can hold a card that just went away with how it ended. Older allotd builds send none.
    #[serde(default)]
    pub ended: Vec<EndedLease>,
    /// Whether a newer release exists and how installing it is going; `None` from allotd builds
    /// that do not check for updates.
    #[serde(default)]
    pub update: Option<UpdateStatus>,
    /// Recent notices of every kind, newest first, with whether Claude has been told yet.
    /// Older allotd builds send none.
    #[serde(default)]
    pub session_notices: Vec<SessionNotice>,
}

/// One registered Claude session.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSession {
    /// Session ID.
    pub session: SessionKey,
    /// Working directory of the session's most recent lease, which names its project; `None`
    /// when no lease gave one.
    pub cwd: Option<String>,
    /// Whether [`UiSession::cwd`] is a whole path the panel may open: `false` when it is
    /// missing or empty, when allotd clipped it, and from allotd builds before panels opened it.
    /// Whether the folder still exists is only known when it is opened.
    #[serde(default)]
    pub cwd_openable: bool,
    /// Live usage of the session's whole process subtree.
    pub usage: ResourceUsage,
    /// The unleased-load notice of the session's ongoing episode: raised, and the session has
    /// neither taken an active lease nor stayed below the threshold for the hold time since.
    /// `None` otherwise, and from allotd builds before panels showed it.
    #[serde(default)]
    pub unleased: Option<SessionNotice>,
    /// Why the session's usage may be missing load; empty when the measurement is complete.
    #[serde(default)]
    pub gaps: Vec<MeasurementGap>,
}

/// An active lease and the process its command runs as.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveJob {
    /// The lease.
    pub lease: Lease,
    /// The command's process, or `None` when the session has no process to show.
    pub process: Option<JobProcess>,
    /// For a benchmark lease, whether the machine was quiet when it was granted; `false` means
    /// it was granted anyway after the longest quiet wait. `None` for other leases and when
    /// the daemon restarted since the grant.
    #[serde(default)]
    pub quiet_at_start: Option<bool>,
    /// What the lease holds in memory and the most it has held; `None` before the first
    /// sample after its grant, and from allotd builds that do not measure it.
    #[serde(default)]
    pub memory: Option<LeaseMemory>,
    /// The lease holder and its running ancestors, nearest first, at most 16: the apps that
    /// may show the window the job runs in. Empty when the holder no longer runs, and from
    /// allotd builds before panels brought the host app forward. An ancestor that exited is
    /// left out, so the chain may be short.
    #[serde(default)]
    pub host_chain: Vec<HostProcess>,
}

/// One process of a job's host chain.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostProcess {
    /// Process ID.
    pub pid: u32,
    /// Start time in seconds since the Unix epoch, which tells a reused PID apart.
    pub start_time: u64,
    /// Executable name, for example `WindowsTerminal.exe`.
    pub name: String,
    /// Full path of the executable; `None` when it could not be read.
    pub exe: Option<String>,
}

/// The process shown for a job.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobProcess {
    /// Process ID.
    pub pid: u32,
    /// Executable name, for example `cargo.exe`.
    pub name: String,
    /// Full path of the executable, for its icon; `None` when it could not be read.
    pub exe: Option<String>,
    /// Whether it belongs to the command's bound process tree, the only tree a kill ends: its
    /// busiest process, or its root while the tree is idle. `false` means it is the session's
    /// busiest process, shown for display only.
    pub bound: bool,
}

/// A queued lease and why it waits.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedJob {
    /// The lease.
    pub lease: Lease,
    /// Place in the queue, starting at 1.
    pub position: u32,
    /// Why it waits, the expected wait, and benchmark progress when it is a benchmark.
    pub verdict: Verdict,
}

/// Machine meters with the share that leases reserve.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meters {
    /// Percentage of each resource that leases never take, from `admission.headroom_pct`.
    pub headroom_pct: f32,
    /// Processor load.
    pub cpu: CpuMeter,
    /// Physical memory.
    pub ram: RamMeter,
    /// Every GPU adapter.
    pub gpus: Vec<GpuMeter>,
    /// Every fixed drive, by drive letter on Windows and by mount point elsewhere.
    pub drives: Vec<DriveUsage>,
}

/// Processor load.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuMeter {
    /// Number of logical processors.
    pub logical_cores: u32,
    /// Total load over the last second, as a percentage of all logical processors.
    pub usage_pct: f32,
    /// Recent once-a-second loads for the sparkline, oldest first, at most 24.
    pub history_pct: Vec<f32>,
    /// Logical cores reserved by active leases.
    pub reserved_cores: f32,
}

/// Physical memory.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RamMeter {
    /// Installed physical memory.
    pub total_mb: u64,
    /// Physical memory in use.
    pub used_mb: u64,
    /// Memory reserved by active leases.
    pub reserved_mb: u64,
}

/// One GPU adapter.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuMeter {
    /// Adapter name, for example `NVIDIA GeForce RTX 4070`.
    pub name: String,
    /// Load of the busiest engine group over the last second, in percent.
    pub busiest_pct: f32,
    /// Dedicated video memory in use; on a unified-memory adapter, the RAM the GPU has
    /// allocated.
    pub vram_used_mb: u64,
    /// Dedicated video memory installed, when the OS reports it; `None` on a unified-memory
    /// adapter.
    pub vram_total_mb: Option<u64>,
    /// Engine load reserved by active leases, in percent. Leases reserve on the adapter with
    /// the most video memory only, so it is 0 on every other adapter.
    pub reserved_pct: f32,
    /// Video memory reserved by active leases; 0 on every adapter but the reserving one. On a
    /// unified-memory adapter it comes out of RAM, on top of the RAM meter's reservation.
    pub reserved_vram_mb: u64,
    /// Whether the adapter's video memory is the machine's RAM, as on Apple Silicon.
    // schemars leaves the default out of the schema for fields that skip it; the generated
    // types need it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(any(feature = "schema", test), schemars(extend("default" = false)))]
    pub unified_memory: bool,
    /// How well each job's GPU load is measured on this adapter.
    #[serde(default, skip_serializing_if = "is_default")]
    #[cfg_attr(any(feature = "schema", test), schemars(extend("default" = "exact")))]
    pub process_load: Accuracy,
}

/// A finished job.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentRun {
    /// Lease the job ran under, if the lease is still stored.
    pub lease_id: Option<LeaseId>,
    /// Session that ran it; `None` for runs recorded before sessions were.
    pub session: Option<SessionKey>,
    /// The lease's label, usually the command as it was run.
    pub command: String,
    /// Working directory of the command.
    pub cwd: String,
    /// Whether [`RecentRun::cwd`] is a whole path the panel may open, as
    /// [`UiSession::cwd_openable`] says.
    #[serde(default)]
    pub cwd_openable: bool,
    /// Profile the lease reserved.
    pub declared: JobProfile,
    /// Start of the run, in milliseconds since the Unix epoch.
    pub started_at_ms: i64,
    /// End of the run, in milliseconds since the Unix epoch.
    pub ended_at_ms: i64,
    /// Why it ended; `None` for runs recorded before causes were.
    pub end_cause: Option<EndCause>,
    /// Background load during the run; present only for benchmark leases.
    pub noise: Option<NoiseReport>,
    /// Median, p90 and max of the job's runs, as `allot history` shows them; `None` when no run
    /// of the job counts, and from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<RunStats>,
}

impl From<JobRun> for RecentRun {
    fn from(run: JobRun) -> Self {
        Self {
            lease_id: run.lease_id,
            session: run.session,
            command: run.command,
            cwd: run.cwd,
            cwd_openable: false,
            declared: run.declared,
            started_at_ms: run.started_at_ms,
            ended_at_ms: run.ended_at_ms,
            end_cause: run.end_cause,
            noise: run.noise,
            stats: None,
        }
    }
}

/// A lease that ended a moment ago: released by its holder, ended by allotd, killed or removed.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndedLease {
    /// The lease.
    pub lease_id: LeaseId,
    /// Session that held it.
    pub session: SessionKey,
    /// The lease's label, usually the command.
    pub command: String,
    /// How it ended.
    pub cause: EndCause,
    /// allotd's reason for the end, for example "no command running and the session idle for
    /// 180s"; empty when none was recorded.
    pub reason: String,
    /// When it was granted, or `None` for a request that never started.
    pub granted_at_ms: Option<i64>,
    /// When it ended, in milliseconds since the Unix epoch.
    pub ended_at_ms: i64,
}

/// A kill or removal that Claude must hear about once.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Lease the notice is about. A lease ends once, so this also identifies the notice.
    pub lease_id: LeaseId,
    /// Session to tell.
    pub session: SessionKey,
    /// What the user did: [`EndCause::Killed`] or [`EndCause::Removed`].
    pub cause: EndCause,
    /// The lease's label, usually the command.
    pub command: String,
    /// Claude Code's ID for the tool call the lease was bound to, or `None` when no hook
    /// reported one. A hook compares it with its own call to say "this command".
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// When the lease ended, in milliseconds since the Unix epoch.
    pub ended_at_ms: i64,
    /// When a hook or tool result told the session, or `None` while it has not been told.
    pub delivered_at_ms: Option<i64>,
}

/// Something a Claude session must hear about once, through a hook or a tool result.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNotice {
    /// Identifies the notice.
    pub id: NoticeId,
    /// Session to tell.
    pub session: SessionKey,
    /// What happened.
    pub kind: NoticeKind,
    /// When it happened: when the lease ended for a kill or removal, when allotd raised it
    /// otherwise. Milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// When a hook or tool result told the session, or `None` while it has not been told.
    pub delivered_at_ms: Option<i64>,
    /// The lease a kill or removal ended, or the lease allotd resized; `None` for the other
    /// kinds.
    #[serde(default)]
    pub lease: Option<NoticeLease>,
    /// What an unleased-load notice saw; `None` for the other kinds.
    #[serde(default)]
    pub load: Option<UnleasedLoad>,
    /// How a resized notice's lease changed; `None` for the other kinds.
    #[serde(default)]
    pub resize: Option<LeaseResize>,
}

impl SessionNotice {
    /// The notice in the shape of clients that know only kills and removals, or `None` for
    /// the other kinds.
    pub fn as_lease_notice(&self) -> Option<Notice> {
        let cause = self.kind.end_cause()?;
        let lease = self.lease.as_ref()?;
        Some(Notice {
            lease_id: lease.lease_id,
            session: self.session.clone(),
            cause,
            command: lease.command.clone(),
            tool_use_id: lease.tool_use_id.clone(),
            ended_at_ms: self.at_ms,
            delivered_at_ms: self.delivered_at_ms,
        })
    }
}

/// What a session notice is about. Generated clients read a kind they do not know as
/// `unknown`, so a later allotd can add kinds that older panels skip.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[cfg_attr(any(feature = "schema", test), schemars(extend("x-open-enum" = true)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NoticeKind {
    /// The user stopped one of the session's jobs.
    Killed,
    /// The user removed one of the session's queued requests.
    Removed,
    /// The session kept the machine busy with no active lease.
    UnleasedLoad,
    /// allotd resized one of the session's running leases to what it measured.
    Resized,
}

impl NoticeKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Killed,
        Self::Removed,
        Self::UnleasedLoad,
        Self::Resized,
    ];

    /// The name used in storage and on the wire, for example `unleased_load`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Killed => "killed",
            Self::Removed => "removed",
            Self::UnleasedLoad => "unleased_load",
            Self::Resized => "resized",
        }
    }

    /// The kind named `name` in storage, or `None` for a name this build does not know.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// The kind of notice a lease that ended with `cause` raises, or `None` when its session
    /// need not be told.
    pub fn of_end(cause: EndCause) -> Option<Self> {
        match cause {
            EndCause::Killed => Some(Self::Killed),
            EndCause::Removed => Some(Self::Removed),
            _ => None,
        }
    }

    /// How the lease ended, for the kinds that are about an ended lease.
    pub fn end_cause(self) -> Option<EndCause> {
        match self {
            Self::Killed => Some(EndCause::Killed),
            Self::Removed => Some(EndCause::Removed),
            Self::UnleasedLoad | Self::Resized => None,
        }
    }
}

/// The lease a kill, removal or resize notice is about.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeLease {
    /// The lease.
    pub lease_id: LeaseId,
    /// The lease's label, usually the command.
    pub command: String,
    /// Claude Code's ID for the newest tool call the lease was bound to, or `None` when no hook
    /// reported one. A hook compares it with its own call to say "this command".
    #[serde(default)]
    pub tool_use_id: Option<String>,
}

/// Heavy work a session ran with no active lease.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnleasedLoad {
    /// When the session became busy, or when its last active lease ended if that was later.
    /// Milliseconds since the Unix epoch.
    pub since_ms: i64,
    /// The session's average load from `since_ms` until the notice was raised, in logical
    /// cores.
    pub cores: f32,
    /// The session's busiest process when the notice was raised, or `None` when the sample
    /// showed none.
    pub busiest: Option<JobProcess>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::assert_json_round_trip;

    #[test]
    fn test_notice_json_round_trip_writes_cause_and_null_delivery() {
        let notice = Notice {
            lease_id: LeaseId(44),
            session: SessionKey("3f2a9c1e-session".into()),
            cause: EndCause::Removed,
            command: "cargo test".into(),
            tool_use_id: Some("toolu_01".into()),
            ended_at_ms: 1_793_000_090_000,
            delivered_at_ms: None,
        };
        assert_json_round_trip(&notice);
        let value = serde_json::to_value(&notice).unwrap();
        assert_eq!(value["lease_id"], 44);
        assert_eq!(value["cause"], "removed");
        assert_eq!(value["tool_use_id"], "toolu_01");
        assert!(value["delivered_at_ms"].is_null());
    }

    #[test]
    fn test_ended_lease_json_round_trip_writes_cause_and_null_grant() {
        let ended = EndedLease {
            lease_id: LeaseId(45),
            session: SessionKey("3f2a9c1e-session".into()),
            command: "npm test".into(),
            cause: EndCause::Expired,
            reason: "holder process exited".into(),
            granted_at_ms: None,
            ended_at_ms: 1_793_000_090_000,
        };
        assert_json_round_trip(&ended);
        let value = serde_json::to_value(&ended).unwrap();
        assert_eq!(value["cause"], "expired");
        assert!(value["granted_at_ms"].is_null());
    }

    #[test]
    fn test_ui_state_from_an_older_allotd_has_no_ended_leases() {
        let mut value = serde_json::to_value(crate::contract::busy()).unwrap();
        value.as_object_mut().unwrap().remove("ended");
        let state: UiState = serde_json::from_value(value).unwrap();
        assert!(state.ended.is_empty());
    }

    #[test]
    fn test_ui_state_from_an_older_allotd_has_no_host_chain_and_no_folder_to_open() {
        let mut value = serde_json::to_value(crate::contract::busy()).unwrap();
        for job in value["active"].as_array_mut().unwrap() {
            job.as_object_mut().unwrap().remove("host_chain");
        }
        for list in ["sessions", "recent"] {
            for row in value[list].as_array_mut().unwrap() {
                row.as_object_mut().unwrap().remove("cwd_openable");
            }
        }
        let state: UiState = serde_json::from_value(value).unwrap();
        assert!(state.active.iter().all(|job| job.host_chain.is_empty()));
        assert!(state.sessions.iter().all(|session| !session.cwd_openable));
        assert!(state.recent.iter().all(|run| !run.cwd_openable));
    }

    #[test]
    fn test_automatic_lease_reaches_a_panel_on_the_job_s_own_lease() {
        let mut state = crate::contract::busy();
        let call = crate::types::AutomaticCall::new("toolu_01");
        state.active[0].lease.automatic = Some(call.clone());
        state.queue[0].lease.automatic = Some(call);

        let value = serde_json::to_value(&state).unwrap();

        assert_eq!(
            value["active"][0]["lease"]["automatic"]["tool_use_id"],
            "toolu_01"
        );
        assert_eq!(
            value["queue"][0]["lease"]["automatic"]["tool_use_id"],
            "toolu_01"
        );
        assert!(value["active"][1]["lease"].get("automatic").is_none());
        let back: UiState = serde_json::from_value(value).unwrap();
        assert_eq!(back, state);
    }

    #[test]
    fn test_ui_state_from_an_older_allotd_has_no_automatic_lease() {
        let mut value = serde_json::to_value(crate::contract::busy()).unwrap();
        for job in value["active"].as_array_mut().unwrap() {
            job["lease"].as_object_mut().unwrap().remove("automatic");
        }
        for job in value["queue"].as_array_mut().unwrap() {
            job["lease"].as_object_mut().unwrap().remove("automatic");
        }

        let state: UiState = serde_json::from_value(value).unwrap();

        assert!(state.active.iter().all(|job| job.lease.automatic.is_none()));
        assert!(state.queue.iter().all(|job| job.lease.automatic.is_none()));
    }

    #[test]
    fn test_gpu_meter_schema_defaults_match_the_rust_defaults() {
        let schema = schemars::schema_for!(GpuMeter);
        let properties = &schema.as_value()["properties"];
        assert_eq!(
            properties["process_load"]["default"],
            serde_json::to_value(Accuracy::default()).unwrap()
        );
        assert_eq!(properties["unified_memory"]["default"], bool::default());
    }

    #[test]
    fn test_gpu_meter_from_an_older_allotd_is_exact_and_not_unified() {
        let old = r#"{"name":"RTX","busiest_pct":1.0,"vram_used_mb":0,"vram_total_mb":null,
                      "reserved_pct":0.0,"reserved_vram_mb":0}"#;
        let meter: GpuMeter = serde_json::from_str(old).unwrap();
        assert!(!meter.unified_memory);
        assert_eq!(meter.process_load, Accuracy::Exact);
    }

    fn unleased_notice() -> SessionNotice {
        SessionNotice {
            id: NoticeId(7),
            session: SessionKey("3f2a9c1e-session".into()),
            kind: NoticeKind::UnleasedLoad,
            at_ms: 1_793_000_090_000,
            delivered_at_ms: None,
            lease: None,
            load: Some(UnleasedLoad {
                since_ms: 1_793_000_030_000,
                cores: 6.25,
                busiest: Some(JobProcess {
                    pid: 4120,
                    name: "python.exe".into(),
                    exe: None,
                    bound: false,
                }),
            }),
            resize: None,
        }
    }

    #[test]
    fn test_session_notice_json_round_trip_writes_kind_and_details() {
        let notice = unleased_notice();
        assert_json_round_trip(&notice);
        let value = serde_json::to_value(&notice).unwrap();
        assert_eq!(value["id"], 7);
        assert_eq!(value["kind"], "unleased_load");
        assert!(value["lease"].is_null());
        assert_eq!(value["load"]["busiest"]["name"], "python.exe");
        assert!(value["resize"].is_null());
    }

    #[test]
    fn test_session_notice_of_a_resize_names_its_lease_and_the_change() {
        let resized = SessionNotice {
            kind: NoticeKind::Resized,
            lease: Some(NoticeLease {
                lease_id: LeaseId(45),
                command: "cargo test --workspace".into(),
                tool_use_id: Some("toolu_02".into()),
            }),
            load: None,
            resize: Some(LeaseResize {
                at_ms: 1_793_000_090_000,
                from_cores: 8.0,
                to_cores: 3.5,
                cause: crate::types::ResizeCause::MeasuredBelow,
                measured_cores: Some(2.6),
                from_ram_mb: None,
                to_ram_mb: None,
                measured_ram_mb: None,
            }),
            ..unleased_notice()
        };
        assert_json_round_trip(&resized);
        let value = serde_json::to_value(&resized).unwrap();
        assert_eq!(value["kind"], "resized");
        assert_eq!(value["resize"]["cause"], "measured_below");
        assert_eq!(value["resize"]["to_cores"], 3.5);
        assert_eq!(resized.as_lease_notice(), None);
        let mut older = serde_json::to_value(unleased_notice()).unwrap();
        older.as_object_mut().unwrap().remove("resize");
        let notice: SessionNotice = serde_json::from_value(older).unwrap();
        assert_eq!(notice.resize, None);
    }

    #[test]
    fn test_session_notice_of_a_kill_converts_to_the_lease_notice() {
        let killed = SessionNotice {
            kind: NoticeKind::Killed,
            lease: Some(NoticeLease {
                lease_id: LeaseId(44),
                command: "cargo test".into(),
                tool_use_id: Some("toolu_01".into()),
            }),
            load: None,
            delivered_at_ms: Some(1_793_000_095_000),
            ..unleased_notice()
        };
        assert_eq!(
            killed.as_lease_notice(),
            Some(Notice {
                lease_id: LeaseId(44),
                session: killed.session.clone(),
                cause: EndCause::Killed,
                command: "cargo test".into(),
                tool_use_id: Some("toolu_01".into()),
                ended_at_ms: 1_793_000_090_000,
                delivered_at_ms: Some(1_793_000_095_000),
            })
        );
        assert_eq!(unleased_notice().as_lease_notice(), None);
    }

    #[test]
    fn test_notice_kind_names_parse_back_and_map_the_user_end_causes() {
        for kind in NoticeKind::ALL {
            assert_eq!(NoticeKind::parse(kind.as_str()), Some(kind));
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
            if let Some(cause) = kind.end_cause() {
                assert_eq!(NoticeKind::of_end(cause), Some(kind));
            }
        }
        for cause in EndCause::ALL {
            assert_eq!(NoticeKind::of_end(cause).is_some(), cause.is_notice());
        }
        assert_eq!(NoticeKind::parse("rescheduled"), None);
    }

    #[test]
    fn test_ui_state_from_an_older_allotd_has_no_session_notices() {
        let mut value = serde_json::to_value(crate::contract::busy()).unwrap();
        value.as_object_mut().unwrap().remove("session_notices");
        let state: UiState = serde_json::from_value(value).unwrap();
        assert!(state.session_notices.is_empty());
    }

    #[test]
    fn test_notice_from_an_older_allotd_has_no_tool_use_id() {
        let old = r#"{"lease_id":1,"session":"s","cause":"killed","command":"cargo build",
                      "ended_at_ms":5,"delivered_at_ms":null}"#;
        let notice: Notice = serde_json::from_str(old).unwrap();
        assert_eq!(notice.tool_use_id, None);
    }
}
