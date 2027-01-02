use std::{fmt, ops::AddAssign};

use serde::{Deserialize, Serialize};

/// Identifies a lease. Assigned by the daemon's database when the lease is first stored.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LeaseId(pub i64);

/// Identifies a session notice. Assigned by the daemon's database when the notice is stored.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoticeId(pub i64);

/// Identifies a Claude Code session by its `CLAUDE_CODE_SESSION_ID`.
///
/// The MCP server reads the value from its environment and the hook reads `session_id` from
/// its stdin JSON; both see the same string.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionKey(pub String);

/// The process a session's leases live and die with.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    /// Session the leases belong to.
    pub session: SessionKey,
    /// PID of the session's Claude Code process (`claude.exe` on Windows, `claude` elsewhere),
    /// the direct parent of its MCP server and its hooks.
    pub pid: u32,
    /// Start time of `pid` in seconds since the Unix epoch. Every OS reuses PIDs, so a process
    /// with the same PID but another start time is not the holder.
    pub pid_start_time: u64,
}

/// One measurement averaged over the sampler's rolling windows.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rolling {
    /// Average over the last second.
    pub avg_1s: f32,
    /// Average over the last 10 seconds.
    pub avg_10s: f32,
    /// Average over the last 60 seconds.
    pub avg_60s: f32,
}

/// Machine-wide CPU load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuStats {
    /// Number of logical processors.
    pub logical_cores: u32,
    /// Total load as a percentage of all logical processors.
    pub usage_pct: Rolling,
    /// Load of each logical processor over the last second.
    pub per_core_pct: Vec<f32>,
}

/// Machine-wide physical memory and commit charge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemStats {
    /// Installed physical memory.
    pub total_mb: u64,
    /// Physical memory in use.
    pub used_mb: u64,
    /// Physical memory available to new allocations without paging.
    pub available_mb: u64,
    /// Committed virtual memory.
    pub commit_used_mb: u64,
    /// Commit limit: physical memory plus page files.
    pub commit_limit_mb: u64,
    /// The part of `used_mb` the OS gives up for new allocations with no harm to the machine,
    /// which admission does not count as load. Only macOS reports any.
    #[serde(default)]
    pub reclaimable_mb: u64,
    /// How short of memory the kernel considers the machine; `None` when the OS does not say.
    /// Only macOS reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<PressureLevel>,
}

/// How short of memory the kernel considers the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PressureLevel {
    /// Memory is not short.
    Normal,
    /// The kernel asks processes to free memory.
    Warning,
    /// The kernel is about to end processes to free memory.
    Critical,
}

/// Utilization of one GPU's engine groups, as percentages.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GpuEngines {
    /// 3D (graphics) engines.
    pub three_d_pct: Rolling,
    /// Compute engines.
    pub compute_pct: Rolling,
    /// Copy engines.
    pub copy_pct: Rolling,
    /// Video encode and decode engines.
    pub video_pct: Rolling,
}

impl GpuEngines {
    /// Load of the busiest engine group, read from the window `pick` selects.
    pub fn busiest(&self, pick: fn(&Rolling) -> f32) -> f32 {
        [
            self.three_d_pct,
            self.compute_pct,
            self.copy_pct,
            self.video_pct,
        ]
        .iter()
        .map(pick)
        .fold(0.0, f32::max)
    }
}

/// One GPU adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuAdapter {
    /// Adapter name, for example `NVIDIA GeForce RTX 4070`.
    pub name: String,
    /// Stable ID of the adapter: on Windows its LUID as it appears in PDH instance names, for
    /// example `0x00000000_0x0000d1a2`; other OSes use their own stable ID.
    pub luid: String,
    /// Engine utilization.
    pub engines: GpuEngines,
    /// Dedicated video memory in use. On a unified-memory adapter, the system memory the GPU
    /// has allocated, which RAM use already counts.
    pub dedicated_used_mb: u64,
    /// Dedicated video memory installed, when the OS reports it; `None` on a unified-memory
    /// adapter, which has none of its own.
    pub dedicated_total_mb: Option<u64>,
    /// Shared system memory in use by the adapter.
    pub shared_used_mb: u64,
    /// Whether the adapter's video memory is the machine's RAM, as on Apple Silicon. Admission
    /// then counts video memory against RAM.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unified_memory: bool,
    /// Where the numbers come from.
    #[serde(default, skip_serializing_if = "is_default")]
    pub source: GpuSource,
    /// How well the source measures each process's engine load.
    #[serde(default, skip_serializing_if = "is_default")]
    pub process_load: Accuracy,
    /// How well the source measures each process's video memory.
    #[serde(default, skip_serializing_if = "is_default")]
    pub process_memory: Accuracy,
}

/// Where a GPU adapter's numbers come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GpuSource {
    /// Windows performance counters. allotd builds that do not name a source ran on Windows
    /// only, so a missing source means this.
    #[default]
    Pdh,
    /// NVIDIA's management library, on Linux.
    Nvml,
    /// The DRM drivers' per-client statistics in `/proc/<pid>/fdinfo`, on Linux.
    DrmFdinfo,
    /// IOKit accelerator statistics, on macOS.
    Iokit,
}

/// How well a GPU source measures something per process.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Accuracy {
    /// Measured per process.
    #[default]
    Exact,
    /// Measured, but only roughly; the machine total is the reliable figure.
    Estimated,
    /// Not measured: per-process values read 0.
    Unavailable,
}

/// Resources used by a process or a group of processes, in the units of [`JobProfile`].
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ResourceUsage {
    /// CPU load in logical cores, for example `2.5` for two and a half busy cores.
    pub cores: f32,
    /// Resident memory; on macOS the physical footprint, as Activity Monitor shows it.
    pub ram_mb: u64,
    /// GPU engine load as a percentage of one adapter.
    pub gpu_pct: f32,
    /// Dedicated video memory.
    pub vram_mb: u64,
}

impl AddAssign for ResourceUsage {
    fn add_assign(&mut self, other: Self) {
        self.cores += other.cores;
        self.ram_mb += other.ram_mb;
        self.gpu_pct += other.gpu_pct;
        self.vram_mb += other.vram_mb;
    }
}

/// Usage of a single process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessUsage {
    /// Process ID.
    pub pid: u32,
    /// Executable name, for example `cargo.exe`.
    pub name: String,
    /// Full path of the executable, when the sampler could read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// Resources the process uses.
    pub usage: ResourceUsage,
}

/// Usage of a session's whole process subtree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionUsage {
    /// The session and its root process.
    pub holder: Holder,
    /// Sum over every process in the subtree.
    pub usage: ResourceUsage,
    /// CPU load of the subtree averaged over the last 10 seconds, in logical cores, or over
    /// the samples since the session was first seen. The machine's `avg_10s` covers the same
    /// window, so the two can be subtracted.
    #[serde(default)]
    pub cores_10s: f32,
    /// The processes in the subtree, busiest first.
    pub processes: Vec<ProcessUsage>,
    /// Why the usage may be missing load a running bound command moved where the sampler
    /// cannot see it; empty when the measurement is complete.
    #[serde(default)]
    pub gaps: Vec<MeasurementGap>,
}

/// One reason a session's usage may be missing load.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasurementGap {
    /// What hides the load.
    pub cause: GapCause,
    /// The process that shows it, when one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// That process's executable name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// What hides load from a session's measurement while a bound command runs. Generated
/// clients read a cause they do not know as `unknown`.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[cfg_attr(any(feature = "schema", test), schemars(extend("x-open-enum" = true)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GapCause {
    /// Windows: the holder runs without a strict job, so processes that leave its tree are
    /// not counted.
    NoHolderJob,
    /// Windows: a process of the bound command runs outside the holder's job (a Microsoft
    /// Store app such as its `pwsh.exe`), so what it leaves behind is not counted.
    LeftJob,
    /// A program that runs load in a VM, a service or a scheduler (`wsl`, `docker`,
    /// `schtasks`, `systemd-run`, ...) runs in the session.
    Launcher,
}

/// What an active lease holds in memory, as allotd measures it while the lease runs.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseMemory {
    /// What the lease holds now, in MB: on Windows the committed memory of the processes
    /// started since its grant, on Linux the memory charged to its cgroup without the file
    /// cache, swap included.
    pub current_mb: u64,
    /// The most it has held since its grant, in MB.
    pub peak_mb: u64,
    /// Whether `peak_mb` is the lease's whole peak. When `false` some of its memory may have
    /// gone unmeasured, so the true peak can be higher.
    pub complete: bool,
    /// Whether the figures are those of the holder's whole session, because the lease has no
    /// job or cgroup of its own. Such a peak is never complete.
    pub whole_session: bool,
}

/// A point-in-time view of the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// When the sample was taken, in milliseconds since the Unix epoch.
    pub taken_at_ms: i64,
    /// CPU load.
    pub cpu: CpuStats,
    /// Memory use.
    pub memory: MemStats,
    /// Every GPU adapter.
    pub gpus: Vec<GpuAdapter>,
    /// Usage of each registered session.
    pub sessions: Vec<SessionUsage>,
    /// Usage of processes outside every registered session.
    pub unattributed: ResourceUsage,
    /// Every fixed drive, by drive letter on Windows and by mount point elsewhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drives: Vec<DriveUsage>,
}

/// Space and activity of one fixed drive.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveUsage {
    /// Drive letter with its colon on Windows, for example `C:`; mount point elsewhere, for
    /// example `/home`.
    pub name: String,
    /// Capacity of the volume.
    pub total_mb: u64,
    /// Space in use.
    pub used_mb: u64,
    /// Bytes read per second over the last second.
    pub read_bytes_per_sec: u64,
    /// Bytes written per second over the last second.
    pub write_bytes_per_sec: u64,
}

/// Resources a job is expected to need while it runs.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JobProfile {
    /// Logical cores the job keeps busy.
    pub cores: f32,
    /// Peak resident memory.
    pub ram_mb: u64,
    /// GPU engine load as a percentage of one adapter.
    pub gpu_pct: f32,
    /// Peak dedicated video memory.
    pub vram_mb: u64,
    /// Expected run time.
    pub est_secs: u64,
}

/// A value outside its range: the field, and what it must be. Displays as one sentence, such
/// as `gpu_pct must be between 0 and 100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeIssue {
    /// The field's key, such as `cores`.
    pub field: &'static str,
    /// What the field must be, such as `must be at most cores`.
    pub allowed: &'static str,
}

impl fmt::Display for RangeIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.field, self.allowed)
    }
}

/// The most cores one job may reserve: more than any machine has, and small enough that every
/// panel holds the value exactly as a 32-bit float.
pub const MAX_CORES: f32 = 4_096.0;

impl JobProfile {
    /// Every value out of range, in field order; empty when the profile is usable.
    pub fn range_issues(&self) -> Vec<RangeIssue> {
        let mut issues = Vec::new();
        if !(0.0..=MAX_CORES).contains(&self.cores) {
            issues.push(RangeIssue {
                field: "cores",
                allowed: "must be between 0 and 4096",
            });
        }
        if !(0.0..=100.0).contains(&self.gpu_pct) {
            issues.push(RangeIssue {
                field: "gpu_pct",
                allowed: "must be between 0 and 100",
            });
        }
        issues
    }

    /// Returns why the profile is unusable, or `None` when every value is in range.
    pub fn invalid_reason(&self) -> Option<RangeIssue> {
        self.range_issues().into_iter().next()
    }

    /// The minimum of a class or preset that names none: half the cores, but at least one
    /// core, or all of them when there are fewer. `light` (1 core) never shrinks.
    pub fn default_min_cores(&self) -> f32 {
        (self.cores / 2.0).max(self.cores.min(1.0))
    }

    /// Returns why `min_cores` cannot be the fewest cores this profile starts with, or `None`
    /// when `0 < min_cores <= cores`.
    pub fn min_cores_reason(&self, min_cores: f32) -> Option<RangeIssue> {
        let allowed = if !(min_cores.is_finite() && min_cores > 0.0) {
            "must be a finite number above 0"
        } else if min_cores > self.cores {
            "must be at most cores"
        } else {
            return None;
        };
        Some(RangeIssue {
            field: "min_cores",
            allowed,
        })
    }

    /// Returns why `min_ram_mb` cannot be the least RAM this profile starts with, or `None`
    /// when `0 < min_ram_mb <= ram_mb`.
    pub fn min_ram_mb_reason(&self, min_ram_mb: u64) -> Option<RangeIssue> {
        let allowed = if min_ram_mb == 0 {
            "must be above 0"
        } else if min_ram_mb > self.ram_mb {
            "must be at most ram_mb"
        } else {
            return None;
        };
        Some(RangeIssue {
            field: "min_ram_mb",
            allowed,
        })
    }

    /// Whether a job of this profile ends within [`QUICK_MAX_SECS`]: a normal lease for it may
    /// start while a benchmark still waits for other leases to end.
    pub fn is_quick(&self) -> bool {
        self.est_secs <= QUICK_MAX_SECS
    }

    /// Whether a job of this profile loads the machine less than an idle desktop app: a
    /// normal lease for it may run beside a benchmark.
    pub fn is_low_impact(&self) -> bool {
        self.cores <= LOW_IMPACT_MAX_CORES
            && self.ram_mb <= LOW_IMPACT_MAX_RAM_MB
            && self.gpu_pct == 0.0
            && self.vram_mb == 0
    }
}

/// The longest expected run time of a quick job.
pub const QUICK_MAX_SECS: u64 = 15;

/// The most cores a low-impact job may use.
pub const LOW_IMPACT_MAX_CORES: f32 = 0.25;

/// The most memory a low-impact job may use.
pub const LOW_IMPACT_MAX_RAM_MB: u64 = 256;

/// Named job profiles. Their values come from the `[classes]` section of the config.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum JobClass {
    /// Short jobs that barely load the machine.
    Light,
    /// Compiles, test suites, and other CPU-bound work.
    CpuHeavy,
    /// Training, rendering, games, and other GPU-bound work.
    GpuHeavy,
    /// Jobs that load both the CPU and the GPU.
    Mixed,
}

impl JobClass {
    /// Every class, in declaration order.
    pub const ALL: [Self; 4] = [Self::Light, Self::CpuHeavy, Self::GpuHeavy, Self::Mixed];

    /// The name used in config files and on the wire, for example `cpu_heavy`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::CpuHeavy => "cpu_heavy",
            Self::GpuHeavy => "gpu_heavy",
            Self::Mixed => "mixed",
        }
    }
}

/// How a lease shares the machine.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LeaseKind {
    /// Runs alongside other leases as long as their reservations fit.
    Normal,
    /// Runs alone on a quiet machine so that measurements are not disturbed.
    BenchmarkExclusive,
}

impl LeaseKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 2] = [Self::Normal, Self::BenchmarkExclusive];

    /// The name used in storage and on the wire, for example `benchmark_exclusive`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::BenchmarkExclusive => "benchmark_exclusive",
        }
    }
}

/// Where a lease is in its lifecycle.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LeaseState {
    /// Waiting for resources.
    Queued,
    /// Granted; its reservation counts against the machine.
    Active,
    /// Released by its holder.
    Released,
    /// Ended by the daemon because the heartbeat stopped or the holder died.
    Expired,
}

impl LeaseState {
    /// Every state, in declaration order.
    pub const ALL: [Self; 4] = [Self::Queued, Self::Active, Self::Released, Self::Expired];

    /// The name used in storage and on the wire, for example `queued`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Active => "active",
            Self::Released => "released",
            Self::Expired => "expired",
        }
    }
}

/// Why a lease ended.
///
/// Kept apart from [`LeaseState`], whose values are fixed by the database's CHECK constraints
/// and by older `allot-mcp` builds that reject unknown states.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EndCause {
    /// Its holder released it.
    Released,
    /// The daemon ended it because the heartbeat stopped or the holder died.
    Expired,
    /// The user stopped the job and its process tree.
    Killed,
    /// The user removed the request from the queue before it started.
    Removed,
}

impl EndCause {
    /// Every cause, in declaration order.
    pub const ALL: [Self; 4] = [Self::Released, Self::Expired, Self::Killed, Self::Removed];

    /// The name used in storage and on the wire, for example `killed`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Expired => "expired",
            Self::Killed => "killed",
            Self::Removed => "removed",
        }
    }

    /// The state a lease that ended this way is stored in. Kills and removals end in
    /// `Expired`: the daemon ended the lease, not its holder, and older clients drop expired
    /// leases the same way.
    pub fn ended_state(self) -> LeaseState {
        match self {
            Self::Released => LeaseState::Released,
            Self::Expired | Self::Killed | Self::Removed => LeaseState::Expired,
        }
    }

    /// Whether the user caused it, so the holder's session must be told once.
    pub fn is_notice(self) -> bool {
        matches!(self, Self::Killed | Self::Removed)
    }

    /// What the user did, in the words allotd's verdicts and allot-mcp's results share, without
    /// a capital or a final stop; `None` for an end the user did not cause.
    pub fn user_action(self) -> Option<&'static str> {
        match self {
            Self::Killed => Some("the user stopped this job in Allot"),
            Self::Removed => {
                Some("the user removed this request from the queue in Allot; it did not run")
            }
            Self::Released | Self::Expired => None,
        }
    }
}

/// A reservation of machine resources for one job.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lease {
    /// Lease ID.
    pub id: LeaseId,
    /// Session that owns the lease.
    pub holder: Holder,
    /// How the lease shares the machine.
    pub kind: LeaseKind,
    /// Lifecycle state.
    pub state: LeaseState,
    /// Class the profile was taken from, or `None` for a custom profile.
    pub class: Option<JobClass>,
    /// Resources reserved while the lease is active. Its cores and RAM are what the lease was
    /// granted, which is less than `asked_cores` and `asked_ram_mb` when the grant shrank to fit.
    pub profile: JobProfile,
    /// Cores the request asked for, after history raised them; `None` for leases from before
    /// minimums were recorded, which asked for `profile.cores`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_cores: Option<f32>,
    /// RAM the request asked for, in MB, after history raised or lowered it; `None` for leases
    /// from before it was recorded, which asked for `profile.ram_mb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_ram_mb: Option<u64>,
    /// The fewest cores the lease may start with; `None` for leases from before minimums were
    /// recorded, which may not shrink.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_cores: Option<f32>,
    /// The least RAM the lease may start with, in MB; `None` when nothing named a minimum, so
    /// its RAM fits whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ram_mb: Option<u64>,
    /// Cores the request declared before history lowered them; `None` when history did not
    /// lower them. A lowered lease counts at these cores for its first seconds, before its
    /// job's load shows in the 10 s averages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_cores: Option<f32>,
    /// What the lease is for, usually the command that will run.
    pub label: String,
    /// Working directory of the command, or empty when the requester did not say.
    #[serde(default)]
    pub cwd: String,
    /// When the lease was requested, in milliseconds since the Unix epoch.
    pub requested_at_ms: i64,
    /// When the lease became active.
    pub granted_at_ms: Option<i64>,
    /// When the lease was released or expired.
    pub ended_at_ms: Option<i64>,
    /// When the lease expires unless a heartbeat arrives first.
    pub expires_at_ms: i64,
    /// Why the lease ended; `None` while it is queued or active, and for leases that ended
    /// before causes were recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_cause: Option<EndCause>,
    /// The commands the lease's holder reported running under it, oldest report first: every
    /// one that runs or may still start, and the newest even after it ended. Empty until the
    /// hook reports one.
    #[serde(default)]
    pub bindings: Vec<LeaseBinding>,
    /// Every time allotd resized the lease while it ran, oldest first; empty when it never did.
    /// `profile` holds the cores and RAM after the newest one.
    // Always written: schemars gives the field its default only then, which the contract
    // emitter needs.
    #[serde(default)]
    pub resizes: Vec<LeaseResize>,
    /// How an answer to a resize holds the lease; `None` while allotd resizes it freely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize_hold: Option<ResizeHold>,
    /// How the lease's command is kept apart from the rest of the machine; `None` where allotd
    /// does not report it, as on Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<LeaseIsolation>,
    /// The tool call the hook took the lease for, which ends with that call; `None` for a lease
    /// a session asked for itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<AutomaticCall>,
}

/// The tool call an automatic lease is for.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomaticCall {
    /// Claude Code's ID for the tool call whose command the lease reserves resources for.
    pub tool_use_id: String,
    /// Claude Code's ID for the background task the call left running (`backgroundTaskId`),
    /// once the call's end reported one; `None` until then and for a call that ran to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_task_id: Option<String>,
    /// Claude Code's ID for the subagent that made the call; `None` for the session's own turn.
    /// Subagents share their parent's session, so only this tells whose turn a lease belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

impl AutomaticCall {
    /// A call of the session's own turn that has not reported a background task.
    pub fn new(tool_use_id: impl Into<String>) -> Self {
        Self {
            tool_use_id: tool_use_id.into(),
            background_task_id: None,
            agent_id: None,
        }
    }
}

impl Lease {
    /// The profile the lease asked for: its reservation with the cores and RAM it asked for,
    /// which differ only when the grant shrank it to fit or a resize changed it.
    pub fn asked_profile(&self) -> JobProfile {
        JobProfile {
            cores: self.asked_cores.unwrap_or(self.profile.cores),
            ram_mb: self.asked_ram_mb.unwrap_or(self.profile.ram_mb),
            ..self.profile
        }
    }

    /// The profile the lease started with, before any resize: what its grant reserved.
    pub fn granted_profile(&self) -> JobProfile {
        JobProfile {
            cores: self
                .resizes
                .first()
                .map_or(self.profile.cores, |resize| resize.from_cores),
            ram_mb: self
                .resizes
                .iter()
                .find_map(|resize| resize.from_ram_mb)
                .unwrap_or(self.profile.ram_mb),
            ..self.profile
        }
    }
}

/// One change of a running lease's reservation: made by allotd from what the lease measured,
/// or by an answer to a resize.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LeaseResize {
    /// When the lease was resized, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// Cores reserved before.
    pub from_cores: f32,
    /// Cores reserved after.
    pub to_cores: f32,
    /// Why allotd resized it.
    pub cause: ResizeCause,
    /// The average cores the lease used over the window that decided it, or `None` when no
    /// measurement decided it.
    #[serde(default)]
    pub measured_cores: Option<f32>,
    /// RAM reserved before, in MB; `None` for a resize that left RAM alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_ram_mb: Option<u64>,
    /// RAM reserved after, in MB; `None` for a resize that left RAM alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_ram_mb: Option<u64>,
    /// The peak RAM, in MB, the lease used over the window that decided it, or `None` when no
    /// measurement of RAM decided it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_ram_mb: Option<u64>,
}

impl LeaseResize {
    /// `from 8.0 to 2.5 cores`, or `None` when it left the cores alone.
    pub fn cores_change(&self) -> Option<String> {
        (self.from_cores.to_bits() != self.to_cores.to_bits())
            .then(|| format!("from {:.1} to {:.1} cores", self.from_cores, self.to_cores))
    }

    /// `from 5632 to 2048 MB of RAM`, or `None` when it left RAM alone.
    pub fn ram_change(&self) -> Option<String> {
        self.from_ram_mb
            .zip(self.to_ram_mb)
            .filter(|(from, to)| from != to)
            .map(|(from, to)| format!("from {from} to {to} MB of RAM"))
    }

    /// What it changed: [`LeaseResize::cores_change`], [`LeaseResize::ram_change`], or both
    /// with "and" between them.
    pub fn change(&self) -> String {
        let parts: Vec<String> = [self.cores_change(), self.ram_change()]
            .into_iter()
            .flatten()
            .collect();
        parts.join(" and ")
    }
}

/// `6.0 cores and 4096 MB of RAM`, or `6.0 cores` without RAM.
pub fn size_text(cores: f32, ram_mb: Option<u64>) -> String {
    let ram = ram_mb.map_or_else(String::new, |mb| format!(" and {mb} MB of RAM"));
    format!("{cores:.1} cores{ram}")
}

/// Why allotd resized a running lease. Generated clients read a cause they do not know as
/// `unknown`, so a later allotd can add causes that older panels show without one.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[cfg_attr(any(feature = "schema", test), schemars(extend("x-open-enum" = true)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ResizeCause {
    /// The lease used well below its reservation for a whole window, so it was lowered.
    MeasuredBelow,
    /// The lease used more cores or RAM than its reservation, so it grew into room that was
    /// free. The same resize may lower the other one.
    MeasuredAbove,
    /// Its holder or the user asked for more, which it took from room that was free.
    AskedMore,
    /// Its holder or the user kept the size it had before allotd's last resize.
    Kept,
    /// Its holder or the user pinned its job's size, which the lease took.
    Pinned,
}

impl ResizeCause {
    /// Every cause, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::MeasuredBelow,
        Self::MeasuredAbove,
        Self::AskedMore,
        Self::Kept,
        Self::Pinned,
    ];

    /// The name used in storage and on the wire, for example `measured_below`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MeasuredBelow => "measured_below",
            Self::MeasuredAbove => "measured_above",
            Self::AskedMore => "asked_more",
            Self::Kept => "kept",
            Self::Pinned => "pinned",
        }
    }

    /// The cause named `name` in storage, or `None` for a name this build does not know.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.as_str() == name)
    }

    /// Whether an answer to a resize made it, rather than allotd's measurement.
    pub fn is_answer(self) -> bool {
        matches!(self, Self::AskedMore | Self::Kept | Self::Pinned)
    }
}

/// How an answer to a resize holds a running lease. Generated clients read a hold they do not
/// know as `unknown`.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[cfg_attr(any(feature = "schema", test), schemars(extend("x-open-enum" = true)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ResizeHold {
    /// Not resized again in this run: its holder or the user asked for more or kept its size.
    Held,
    /// Its job's size is pinned: never lowered, and grown back up to the pin when room frees.
    Pinned,
}

impl ResizeHold {
    /// Every hold, in declaration order.
    pub const ALL: [Self; 2] = [Self::Held, Self::Pinned];

    /// The name used in storage and on the wire, for example `held`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Pinned => "pinned",
        }
    }

    /// The hold named `name` in storage, or `None` for a name this build does not know.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|hold| hold.as_str() == name)
    }
}

/// How a lease's command is accounted for and stopped.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaseIsolation {
    /// Whether the command runs in its own cgroup or is followed as a process tree.
    pub kind: IsolationKind,
    /// Name of the systemd scope that holds the command, for example
    /// `allot-lease-42.scope`; `None` without a cgroup.
    pub scope: Option<String>,
    /// Caps the OS enforces on the command.
    pub limits: EnforcedLimits,
}

/// How a lease's processes are found and stopped.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum IsolationKind {
    /// A cgroup of its own: exact usage, and a kill ends every process in it at once.
    Cgroup,
    /// The process tree under the command's root, followed sample by sample.
    Tree,
}

/// Caps the OS enforces on a lease's cgroup; each is `None` when not enforced.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct EnforcedLimits {
    /// CPU time limit in logical cores.
    pub cpu_cores: Option<f32>,
    /// Memory above which the OS throttles the command and reclaims its memory.
    pub memory_high_mb: Option<u64>,
    /// Memory at which the OS kills the command.
    pub memory_max_mb: Option<u64>,
}

/// Whether `value` is its type's default, which such fields leave off the wire.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A command a lease covers, as the PreToolUse hook or `allot guard` reported it, and the
/// process tree it runs as once that is found. A lease keeps one per reported tool call and one
/// per guard process.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseBinding {
    /// Claude Code's ID for the tool call that runs the command, or, for a guard, an ID made
    /// from the guard process.
    pub tool_use_id: String,
    /// When the command was reported, in milliseconds since the Unix epoch. Processes that
    /// started before it are never part of the command.
    pub bound_at_ms: i64,
    /// Root of the command's process tree; `None` until it is found.
    pub root: Option<BoundProcess>,
    /// Whether `allot guard` reported the command. Its root is the guard process from the
    /// start and is never replaced; the command is the tree below it.
    // Always written: schemars gives the field its default only then, which the contract
    // emitter needs.
    #[serde(default)]
    pub guard: bool,
    /// Whether the PostToolUse hook reported the call as ended: its command starts nothing
    /// more. Kept only while allotd runs, and never sent.
    #[serde(skip)]
    pub ended: bool,
}

impl LeaseBinding {
    /// The report of the tool call `tool_use_id` at `bound_at_ms`, whose command has not been
    /// found yet.
    pub fn of_call(tool_use_id: impl Into<String>, bound_at_ms: i64) -> Self {
        Self {
            tool_use_id: tool_use_id.into(),
            bound_at_ms,
            root: None,
            guard: false,
            ended: false,
        }
    }

    /// The binding `allot guard` reports for its own `process`, at `bound_at_ms`.
    pub fn guard(process: BoundProcess, bound_at_ms: i64) -> Self {
        Self {
            tool_use_id: format!("guard-{}-{}", process.pid, process.start_time),
            bound_at_ms,
            root: Some(process),
            guard: true,
            ended: false,
        }
    }
}

/// One process, identified across PID reuse.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundProcess {
    /// Process ID.
    pub pid: u32,
    /// Start time of `pid` in seconds since the Unix epoch, as in [`Holder::pid_start_time`].
    pub start_time: u64,
}

/// Load from processes outside the holder's session while a benchmark lease was active.
///
/// CPU is the summed per-process load of every other session and of processes outside all
/// sessions. Kernel and interrupt time belongs to no process, so it is not counted: it would
/// otherwise charge the benchmark's own system time as noise.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NoiseReport {
    /// Average CPU load of other processes, as a percentage of all logical processors.
    pub avg_cpu_pct: f32,
    /// Peak CPU load of other processes.
    pub peak_cpu_pct: f32,
    /// Average GPU engine load of other processes, as a percentage of one adapter.
    pub avg_gpu_pct: f32,
    /// Peak GPU engine load of other processes.
    pub peak_gpu_pct: f32,
    /// Whether the machine met the quiet limits when the lease was granted. `false` means it
    /// was granted anyway after the longest quiet wait.
    pub quiet_at_start: bool,
}

/// Average load of a lease holder's session over only the samples in which it was busy, so
/// the idle time before and after the command does not water the load down.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BusyUsage {
    /// Average CPU load in logical cores.
    pub cores: f32,
    /// Average GPU engine load as a percentage of one adapter.
    pub gpu_pct: f32,
}

/// One finished lease with what its holder's session used, kept for history-based estimates.
#[cfg_attr(any(feature = "schema", test), derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRun {
    /// Lease the job ran under, if the lease is still stored.
    pub lease_id: Option<LeaseId>,
    /// Session that ran the job; `None` for runs recorded before sessions were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionKey>,
    /// Why the run ended; `None` for runs recorded before causes were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_cause: Option<EndCause>,
    /// Normalized command plus working directory, used to find similar runs.
    pub fingerprint: String,
    /// The lease's label, usually the command as it was run.
    pub command: String,
    /// Working directory of the command.
    pub cwd: String,
    /// Profile the lease reserved, which may already include an earlier estimate.
    pub declared: JobProfile,
    /// Peak usage of the holder's session during the run.
    pub peak: ResourceUsage,
    /// The most the lease's own job or cgroup held, in MB; `None` unless that peak is
    /// complete, and for runs recorded before it was measured. Estimates do not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_peak_ram_mb: Option<u64>,
    /// Average usage of the holder's session during the run.
    pub avg: ResourceUsage,
    /// Average load while the session was busy; `None` when it never was, and for runs
    /// recorded before this was measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<BusyUsage>,
    /// Start of the run, in milliseconds since the Unix epoch.
    pub started_at_ms: i64,
    /// End of the run, in milliseconds since the Unix epoch.
    pub ended_at_ms: i64,
    /// Background load during the run; recorded only for benchmark leases.
    pub noise: Option<NoiseReport>,
    /// Whether the session held another active lease during the run. Usage is measured per
    /// session, so such a run mixes several jobs and estimates leave it out.
    pub overlapped: bool,
    /// Whether the lease started with less RAM than it asked for. Its command was narrowed to
    /// fit, so the run shows less than the job needs and estimates leave it out.
    #[serde(default)]
    pub ram_shrunk: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{assert_json_round_trip, sample_lease, sample_snapshot};

    fn profile_with(cores: f32, gpu_pct: f32) -> JobProfile {
        JobProfile {
            cores,
            ram_mb: 1024,
            gpu_pct,
            vram_mb: 0,
            est_secs: 60,
        }
    }

    #[test]
    fn test_snapshot_json_round_trip_preserves_every_field() {
        assert_json_round_trip(&sample_snapshot());
    }

    #[test]
    fn test_memory_pressure_is_left_out_when_unknown_and_optional_when_read() {
        let mut memory = sample_snapshot().memory;
        memory.pressure = None;
        let older = serde_json::to_value(memory).unwrap();
        assert!(older.get("pressure").is_none(), "{older}");
        assert_eq!(serde_json::from_value::<MemStats>(older).unwrap(), memory);

        memory.pressure = Some(PressureLevel::Warning);
        assert_eq!(serde_json::to_value(memory).unwrap()["pressure"], "warning");
        assert_json_round_trip(&memory);
    }

    #[test]
    fn test_lease_json_round_trip_preserves_every_field() {
        assert_json_round_trip(&sample_lease());
    }

    #[test]
    fn test_lease_json_uses_snake_case_enums_and_bare_ids() {
        let value = serde_json::to_value(sample_lease()).unwrap();
        assert_eq!(value["id"], 7);
        assert_eq!(value["holder"]["session"], "3f2a9c1e-session");
        assert_eq!(value["kind"], "benchmark_exclusive");
        assert_eq!(value["state"], "active");
        assert_eq!(value["class"], "cpu_heavy");
    }

    #[test]
    fn test_enum_as_str_matches_serde_name() {
        for class in JobClass::ALL {
            assert_eq!(serde_json::to_value(class).unwrap(), class.as_str());
        }
        for kind in LeaseKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
        for state in LeaseState::ALL {
            assert_eq!(serde_json::to_value(state).unwrap(), state.as_str());
        }
        for cause in EndCause::ALL {
            assert_eq!(serde_json::to_value(cause).unwrap(), cause.as_str());
        }
    }

    #[test]
    fn test_lease_with_end_cause_round_trips_and_writes_snake_case() {
        let lease = Lease {
            state: LeaseState::Released,
            ended_at_ms: Some(1_793_000_090_000),
            end_cause: Some(EndCause::Killed),
            ..sample_lease()
        };
        assert_json_round_trip(&lease);
        assert_eq!(serde_json::to_value(&lease).unwrap()["end_cause"], "killed");
    }

    #[test]
    fn test_lease_without_end_cause_omits_the_field() {
        let value = serde_json::to_value(sample_lease()).unwrap();
        assert!(value.get("end_cause").is_none());
        assert!(value.get("binding").is_none());
    }

    #[test]
    fn test_ram_minimum_and_resized_ram_round_trip_and_stay_out_when_unknown() {
        let resize = LeaseResize {
            at_ms: 1_793_000_300_000,
            from_cores: 8.0,
            to_cores: 8.0,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: None,
            from_ram_mb: Some(5_632),
            to_ram_mb: Some(2_048),
            measured_ram_mb: Some(900),
        };
        let lease = Lease {
            asked_ram_mb: Some(8_192),
            min_ram_mb: Some(2_048),
            resizes: vec![resize],
            ..sample_lease()
        };
        assert_json_round_trip(&lease);

        let without = LeaseResize {
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
            ..resize
        };
        let value = serde_json::to_value(Lease {
            resizes: vec![without],
            ..sample_lease()
        })
        .unwrap();
        assert!(value.get("asked_ram_mb").is_none());
        assert!(value.get("min_ram_mb").is_none());
        for field in ["from_ram_mb", "to_ram_mb", "measured_ram_mb"] {
            assert!(value["resizes"][0].get(field).is_none(), "{field}");
        }
        let lease: Lease = serde_json::from_value(value).unwrap();
        assert_eq!((lease.asked_ram_mb, lease.min_ram_mb), (None, None));
        assert_eq!(lease.resizes, [without]);
    }

    #[test]
    fn test_automatic_call_round_trips_and_stays_out_for_an_explicit_lease() {
        let call = AutomaticCall {
            tool_use_id: "toolu_01".into(),
            background_task_id: Some("bash_7".into()),
            agent_id: Some("agent_1".into()),
        };
        let lease = Lease {
            automatic: Some(call),
            ..sample_lease()
        };
        assert_json_round_trip(&lease);
        let value = serde_json::to_value(&lease).unwrap();
        assert_eq!(value["automatic"]["tool_use_id"], "toolu_01");
        assert_eq!(value["automatic"]["background_task_id"], "bash_7");

        let before_the_task = serde_json::to_value(Lease {
            automatic: Some(AutomaticCall::new("toolu_01")),
            ..sample_lease()
        })
        .unwrap();
        assert!(
            before_the_task["automatic"]
                .get("background_task_id")
                .is_none()
        );
        let explicit = serde_json::to_value(sample_lease()).unwrap();
        assert!(explicit.get("automatic").is_none());
    }

    #[test]
    fn test_lease_from_an_older_daemon_reads_as_explicit() {
        let mut value = serde_json::to_value(sample_lease()).unwrap();
        value.as_object_mut().unwrap().remove("automatic");
        let lease: Lease = serde_json::from_value(value).unwrap();
        assert_eq!(lease, sample_lease());
        assert_eq!(lease.automatic, None);
    }

    #[test]
    fn test_resize_change_names_only_what_changed() {
        let resize = |to_cores, ram: Option<(u64, u64)>| LeaseResize {
            at_ms: 0,
            from_cores: 8.0,
            to_cores,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: None,
            from_ram_mb: ram.map(|(from, _)| from),
            to_ram_mb: ram.map(|(_, to)| to),
            measured_ram_mb: None,
        };
        assert_eq!(resize(3.5, None).change(), "from 8.0 to 3.5 cores");
        assert_eq!(
            resize(8.0, Some((2_048, 4_096))).change(),
            "from 2048 to 4096 MB of RAM"
        );
        assert_eq!(
            resize(3.5, Some((2_048, 4_096))).change(),
            "from 8.0 to 3.5 cores and from 2048 to 4096 MB of RAM"
        );
    }

    #[test]
    fn test_granted_profile_is_the_size_before_the_first_resize_of_each_resource() {
        let resize = |from_cores, to_cores, from_ram_mb, to_ram_mb| LeaseResize {
            at_ms: 1_793_000_300_000,
            from_cores,
            to_cores,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: None,
            from_ram_mb,
            to_ram_mb,
            measured_ram_mb: None,
        };
        // Granted 6 of 8 cores and 3 of 4 GB, then lowered: its cores alone, then its RAM too.
        let lease = Lease {
            profile: JobProfile {
                ram_mb: 2_048,
                ..profile_with(3.0, 0.0)
            },
            asked_cores: Some(8.0),
            asked_ram_mb: Some(4_096),
            resizes: vec![
                resize(6.0, 4.0, None, None),
                resize(4.0, 3.0, Some(3_072), Some(2_048)),
            ],
            ..sample_lease()
        };
        let sizes = |profile: JobProfile| (profile.cores, profile.ram_mb);
        assert_eq!(sizes(lease.granted_profile()), (6.0, 3_072));
        assert_eq!(sizes(lease.asked_profile()), (8.0, 4_096));

        // Without resizes or recorded sizes, all three are the reservation.
        let plain = sample_lease();
        assert_eq!(plain.granted_profile(), plain.profile);
        assert_eq!(plain.asked_profile(), plain.profile);
    }

    #[test]
    fn test_min_ram_reason_takes_above_zero_up_to_the_profiles_ram() {
        let profile = profile_with(2.0, 0.0);
        let ram = profile.ram_mb;
        assert_eq!(profile.min_ram_mb_reason(1), None);
        assert_eq!(profile.min_ram_mb_reason(ram), None);
        let zero = profile.min_ram_mb_reason(0).unwrap();
        assert_eq!(zero.to_string(), "min_ram_mb must be above 0");
        let over = profile.min_ram_mb_reason(ram + 1).unwrap();
        assert_eq!(over.to_string(), "min_ram_mb must be at most ram_mb");
    }

    #[test]
    fn test_lease_with_asked_and_min_cores_round_trips_and_omits_them_when_unknown() {
        let lease = Lease {
            asked_cores: Some(8.0),
            min_cores: Some(4.0),
            declared_cores: None,
            ..sample_lease()
        };
        assert_json_round_trip(&lease);
        let value = serde_json::to_value(&lease).unwrap();
        assert_eq!(value["asked_cores"], 8.0);
        assert_eq!(value["min_cores"], 4.0);
        let unknown = serde_json::to_value(sample_lease()).unwrap();
        assert!(unknown.get("asked_cores").is_none());
        assert!(unknown.get("min_cores").is_none());
    }

    #[test]
    fn test_lease_with_bindings_round_trips_with_and_without_root() {
        let pending = LeaseBinding {
            tool_use_id: "toolu_01AbC".into(),
            bound_at_ms: 1_793_000_013_000,
            root: None,
            guard: false,
            ended: false,
        };
        let bound = LeaseBinding {
            root: Some(BoundProcess {
                pid: 30_112,
                start_time: 1_793_000_013,
            }),
            ..pending.clone()
        };
        assert_json_round_trip(&Lease {
            bindings: vec![pending, bound],
            ..sample_lease()
        });
    }

    #[test]
    fn test_v0_1_shapes_decode_without_new_fields() {
        let mut lease = serde_json::to_value(sample_lease()).unwrap();
        lease.as_object_mut().unwrap().remove("end_cause");
        let lease: Lease = serde_json::from_value(lease).unwrap();
        assert_eq!(lease.end_cause, None);
        assert!(lease.bindings.is_empty());
        assert_eq!(lease.isolation, None);
        assert_eq!((lease.asked_cores, lease.min_cores), (None, None));

        let mut snapshot = serde_json::to_value(sample_snapshot()).unwrap();
        snapshot.as_object_mut().unwrap().remove("drives");
        snapshot["sessions"][0]["processes"][0]
            .as_object_mut()
            .unwrap()
            .remove("exe");
        let snapshot: Snapshot = serde_json::from_value(snapshot).unwrap();
        assert!(snapshot.drives.is_empty());
        assert_eq!(snapshot.sessions[0].processes[0].exe, None);
    }

    #[test]
    fn test_windows_adapter_and_lease_omit_every_cross_platform_field() {
        let snapshot = serde_json::to_value(sample_snapshot()).unwrap();
        let gpu = snapshot["gpus"][0].as_object().unwrap();
        for field in ["unified_memory", "source", "process_load", "process_memory"] {
            assert!(gpu.get(field).is_none(), "{field}");
        }
        let lease = serde_json::to_value(sample_lease()).unwrap();
        assert!(lease.get("isolation").is_none());
    }

    #[test]
    fn test_adapter_from_an_older_allotd_is_a_windows_adapter() {
        let mut value = serde_json::to_value(&sample_snapshot().gpus[0]).unwrap();
        let object = value.as_object_mut().unwrap();
        for field in ["unified_memory", "source", "process_load", "process_memory"] {
            object.remove(field);
        }
        let gpu: GpuAdapter = serde_json::from_value(value).unwrap();
        assert!(!gpu.unified_memory);
        assert_eq!(gpu.source, GpuSource::Pdh);
        assert_eq!(gpu.process_load, Accuracy::Exact);
        assert_eq!(gpu.process_memory, Accuracy::Exact);
    }

    #[test]
    fn test_unified_adapter_round_trips_and_writes_snake_case() {
        let gpu = GpuAdapter {
            name: "Apple M3 Max".into(),
            luid: "4294969310".into(),
            dedicated_used_mb: 9_216,
            dedicated_total_mb: None,
            shared_used_mb: 0,
            unified_memory: true,
            source: GpuSource::Iokit,
            process_load: Accuracy::Estimated,
            process_memory: Accuracy::Unavailable,
            ..sample_snapshot().gpus[0].clone()
        };
        assert_json_round_trip(&gpu);
        let value = serde_json::to_value(&gpu).unwrap();
        assert_eq!(value["unified_memory"], true);
        assert_eq!(value["source"], "iokit");
        assert_eq!(value["process_load"], "estimated");
        assert_eq!(value["process_memory"], "unavailable");
        let fdinfo = serde_json::to_value(GpuSource::DrmFdinfo).unwrap();
        assert_eq!(fdinfo, "drm_fdinfo");
    }

    #[test]
    fn test_lease_with_isolation_round_trips_for_cgroup_and_tree() {
        let cgroup = LeaseIsolation {
            kind: IsolationKind::Cgroup,
            scope: Some("allot-lease-7.scope".into()),
            limits: EnforcedLimits {
                cpu_cores: Some(8.0),
                memory_high_mb: Some(4096),
                memory_max_mb: Some(6144),
            },
        };
        let tree = LeaseIsolation {
            kind: IsolationKind::Tree,
            scope: None,
            limits: EnforcedLimits::default(),
        };
        for isolation in [cgroup, tree] {
            assert_json_round_trip(&Lease {
                isolation: Some(isolation),
                ..sample_lease()
            });
        }
        let value = serde_json::to_value(Lease {
            isolation: Some(LeaseIsolation {
                kind: IsolationKind::Tree,
                scope: None,
                limits: EnforcedLimits::default(),
            }),
            ..sample_lease()
        })
        .unwrap();
        assert_eq!(value["isolation"]["kind"], "tree");
        assert!(value["isolation"]["scope"].is_null());
        assert!(value["isolation"]["limits"]["memory_max_mb"].is_null());
    }

    #[test]
    fn test_snapshot_without_drives_and_exe_omits_both_fields() {
        let mut snapshot = sample_snapshot();
        snapshot.drives.clear();
        snapshot.sessions[0].processes[0].exe = None;
        let value = serde_json::to_value(snapshot).unwrap();
        assert!(value.get("drives").is_none());
        assert!(value["sessions"][0]["processes"][0].get("exe").is_none());
    }

    #[test]
    fn test_gpu_engines_busiest_reads_the_picked_window_of_the_busiest_group() {
        let rolling = |avg_1s, avg_10s| Rolling {
            avg_1s,
            avg_10s,
            avg_60s: 0.0,
        };
        let engines = GpuEngines {
            three_d_pct: rolling(12.0, 40.0),
            compute_pct: rolling(55.5, 20.0),
            copy_pct: rolling(1.0, 1.0),
            video_pct: rolling(0.0, 0.0),
        };
        assert_eq!(engines.busiest(|load| load.avg_1s), 55.5);
        assert_eq!(engines.busiest(|load| load.avg_10s), 40.0);
        assert_eq!(GpuEngines::default().busiest(|load| load.avg_1s), 0.0);
    }

    #[test]
    fn test_resource_usage_add_assign_sums_every_field() {
        let mut total = ResourceUsage {
            cores: 1.5,
            ram_mb: 100,
            gpu_pct: 10.0,
            vram_mb: 64,
        };
        total += ResourceUsage {
            cores: 2.25,
            ram_mb: 50,
            gpu_pct: 5.5,
            vram_mb: 0,
        };
        assert_eq!(
            total,
            ResourceUsage {
                cores: 3.75,
                ram_mb: 150,
                gpu_pct: 15.5,
                vram_mb: 64,
            }
        );
    }

    #[test]
    fn test_noise_report_json_round_trip_preserves_every_field() {
        assert_json_round_trip(&NoiseReport {
            avg_cpu_pct: 2.5,
            peak_cpu_pct: 9.0,
            avg_gpu_pct: 0.5,
            peak_gpu_pct: 3.25,
            quiet_at_start: false,
        });
    }

    #[test]
    fn test_lease_without_cwd_field_deserializes_with_empty_cwd() {
        let mut value = serde_json::to_value(sample_lease()).unwrap();
        value.as_object_mut().unwrap().remove("cwd");
        let lease: Lease = serde_json::from_value(value).unwrap();
        assert_eq!(lease.cwd, "");
    }

    #[test]
    fn test_job_run_json_round_trip_preserves_every_field() {
        let usage = ResourceUsage {
            cores: 6.5,
            ram_mb: 2800,
            gpu_pct: 0.0,
            vram_mb: 0,
        };
        assert_json_round_trip(&JobRun {
            lease_id: Some(LeaseId(3)),
            session: Some(SessionKey("3f2a9c1e-session".into())),
            end_cause: Some(EndCause::Killed),
            fingerprint: r"cargo build -p allotd|e:\work\app".into(),
            command: "cargo build -p allotd 2>&1".into(),
            cwd: r"E:\work\app".into(),
            declared: profile_with(8.0, 0.0),
            peak: usage,
            lease_peak_ram_mb: Some(5_200),
            avg: usage,
            busy: Some(BusyUsage {
                cores: 7.25,
                gpu_pct: 0.0,
            }),
            started_at_ms: 1_793_000_000_000,
            ended_at_ms: 1_793_000_095_000,
            noise: None,
            overlapped: true,
            ram_shrunk: true,
        });
    }

    #[test]
    fn test_job_profile_invalid_reason_in_range_is_none() {
        assert_eq!(profile_with(0.0, 0.0).invalid_reason(), None);
        assert_eq!(profile_with(16.0, 100.0).invalid_reason(), None);
    }

    #[test]
    fn test_job_profile_invalid_reason_out_of_range_names_field() {
        let field = |cores, gpu_pct| profile_with(cores, gpu_pct).invalid_reason().unwrap().field;
        assert_eq!(field(-1.0, 0.0), "cores");
        assert_eq!(field(f32::NAN, 0.0), "cores");
        assert_eq!(field(1.0, 101.0), "gpu_pct");
        assert_eq!(field(1.0, f32::NAN), "gpu_pct");
    }

    #[test]
    fn test_job_profile_range_issues_lists_every_field_and_keeps_the_old_text() {
        let issues = profile_with(-1.0, 101.0).range_issues();
        let fields: Vec<_> = issues.iter().map(|issue| issue.field).collect();
        assert_eq!(fields, ["cores", "gpu_pct"]);
        assert_eq!(issues[0].to_string(), "cores must be between 0 and 4096");
        assert_eq!(issues[1].to_string(), "gpu_pct must be between 0 and 100");
        assert!(profile_with(MAX_CORES, 0.0).range_issues().is_empty());
        assert_eq!(profile_with(MAX_CORES + 1.0, 0.0).range_issues().len(), 1);
        assert_eq!(profile_with(f32::INFINITY, 0.0).range_issues().len(), 1);
        let min = profile_with(2.0, 0.0).min_cores_reason(3.0).unwrap();
        assert_eq!(min.to_string(), "min_cores must be at most cores");
    }
}
