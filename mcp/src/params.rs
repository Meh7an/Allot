//! Tool parameters as Claude sends them, and their conversion to API types.

use allot_shared::{
    api::{ProfileSpec, ResizeAnswer},
    types::{JobClass, JobProfile, LeaseKind},
};
use schemars::JsonSchema;
use serde::Deserialize;

const DEFAULT_EST_SECS: u64 = 300;
/// How long `acquire_lease` waits for a grant unless told otherwise.
pub const DEFAULT_WAIT_SECS: u64 = 60;

/// A named resource class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClassParam {
    /// Short jobs that barely load the machine.
    Light,
    /// Compiles, test suites, and other CPU-bound work.
    CpuHeavy,
    /// Training, rendering, games, and other GPU-bound work.
    GpuHeavy,
    /// Jobs that load both CPU and GPU.
    Mixed,
}

impl From<ClassParam> for JobClass {
    fn from(class: ClassParam) -> Self {
        match class {
            ClassParam::Light => Self::Light,
            ClassParam::CpuHeavy => Self::CpuHeavy,
            ClassParam::GpuHeavy => Self::GpuHeavy,
            ClassParam::Mixed => Self::Mixed,
        }
    }
}

/// How the job shares the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KindParam {
    /// Runs alongside other jobs while their reservations fit.
    #[default]
    Normal,
    /// Waits for a quiet machine and runs alone, for trustworthy measurements.
    BenchmarkExclusive,
}

impl From<KindParam> for LeaseKind {
    fn from(kind: KindParam) -> Self {
        match kind {
            KindParam::Normal => Self::Normal,
            KindParam::BenchmarkExclusive => Self::BenchmarkExclusive,
        }
    }
}

/// The resources a job needs: `class`, `preset`, or a custom profile with at least `cores` and
/// `ram_mb`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct ProfileParams {
    /// Named class; omit when giving a preset or a custom profile.
    #[serde(default)]
    pub class: Option<ClassParam>,
    /// Named preset sized between the classes, from `allot classes`: cpu_small, cpu_medium,
    /// gpu_small, quick (ends within 15 s, may start while a benchmark drains), low_impact
    /// (at most 0.25 cores, runs beside a benchmark).
    #[serde(default)]
    pub preset: Option<String>,
    /// Custom profile: logical cores the job keeps busy.
    #[serde(default)]
    pub cores: Option<f32>,
    /// Custom profile: peak memory in MB.
    #[serde(default)]
    pub ram_mb: Option<u64>,
    /// Custom profile: GPU engine load in percent of one adapter (default 0).
    #[serde(default)]
    pub gpu_pct: Option<f32>,
    /// Custom profile: peak video memory in MB (default 0).
    #[serde(default)]
    pub vram_mb: Option<u64>,
    /// Custom profile: expected run time in seconds (default 300).
    #[serde(default)]
    pub est_secs: Option<u64>,
    /// The fewest cores the job can start with, above 0 and at most its cores; goes with any
    /// form (default: the class or preset's minimum; half a custom profile's cores, at least 1).
    #[serde(default)]
    pub min_cores: Option<f32>,
    /// The least RAM in MB the job can start with, above 0 and at most its RAM; goes with any
    /// form (default: the class or preset's, if it has one; otherwise RAM fits whole).
    /// Leave it out by default: history never lowers a request below it. For a command you can
    /// narrow to fewer jobs or threads, call can_fit without it first, and give it only when a
    /// reason starts "RAM:", at about half the MB requested there; when the reasons then say
    /// "granted X of Y GB RAM", lower its -j or --test-threads to fit.
    #[serde(default)]
    pub min_ram_mb: Option<u64>,
}

impl ProfileParams {
    /// The profile as the daemon expects it.
    ///
    /// # Errors
    ///
    /// A message for Claude when more than one form or none is given, or a custom profile
    /// lacks `cores` or `ram_mb`.
    pub fn to_spec(&self) -> Result<ProfileSpec, String> {
        let custom = self.cores.is_some()
            || self.ram_mb.is_some()
            || self.gpu_pct.is_some()
            || self.vram_mb.is_some()
            || self.est_secs.is_some();
        let preset = self.preset.as_deref().map(str::trim);
        let forms =
            usize::from(self.class.is_some()) + usize::from(preset.is_some()) + usize::from(custom);
        if forms > 1 {
            return Err(
                "give only one of `class`, `preset`, or a custom profile, not several".to_owned(),
            );
        }
        if let Some(name) = preset {
            return Ok(ProfileSpec::Preset(name.to_owned()));
        }
        match (self.class, custom) {
            (Some(class), _) => Ok(ProfileSpec::Class(class.into())),
            (None, true) => {
                let (Some(cores), Some(ram_mb)) = (self.cores, self.ram_mb) else {
                    return Err("a custom profile needs both `cores` and `ram_mb`".to_owned());
                };
                Ok(ProfileSpec::Custom(JobProfile {
                    cores,
                    ram_mb,
                    gpu_pct: self.gpu_pct.unwrap_or(0.0),
                    vram_mb: self.vram_mb.unwrap_or(0),
                    est_secs: self.est_secs.unwrap_or(DEFAULT_EST_SECS),
                }))
            }
            (None, false) => Err(
                "give `class` (for example cpu_heavy), `preset` (for example cpu_small), or a \
                 custom profile"
                    .to_owned(),
            ),
        }
    }
}

/// Parameters of `can_fit`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct CanFitParams {
    /// The resources the job needs.
    #[serde(flatten)]
    pub profile: ProfileParams,
    /// How the job shares the machine (default normal).
    #[serde(default)]
    pub kind: KindParam,
    /// The command, for example `cargo build --release`. With it, the estimate also uses
    /// what earlier runs of the same command in the same directory needed.
    #[serde(default)]
    pub label: Option<String>,
    /// Directory the command runs in (default: the session's working directory).
    #[serde(default)]
    pub cwd: Option<String>,
}

/// Parameters of `acquire_lease`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct AcquireParams {
    /// Keep waiting for this queued lease instead of requesting a new one; it keeps its
    /// place. The profile, kind, and label are then ignored.
    #[serde(default)]
    pub lease_id: Option<i64>,
    /// The resources to reserve.
    #[serde(flatten)]
    pub profile: ProfileParams,
    /// How the job shares the machine (default normal).
    #[serde(default)]
    pub kind: KindParam,
    /// The command that will run, shown to other sessions, for example `cargo build --release`.
    /// Required for a new lease.
    #[serde(default)]
    pub label: String,
    /// Directory the command runs in (default: the session's working directory). Earlier
    /// runs of the same command there can raise the reserved profile.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Seconds to wait for the lease to start before returning it still queued (default 60,
    /// at most 120).
    #[serde(default)]
    pub wait_secs: Option<u64>,
}

/// Parameters of `release_lease`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct ReleaseParams {
    /// The lease to end, as returned by `acquire_lease`.
    pub lease_id: i64,
}

/// An answer to a resize of a running lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerParam {
    /// Grow to `cores` and `ram_mb` (default: what the lease asked for) as far as free room
    /// allows, and resize no more in this run, for a job about to get heavier.
    More,
    /// Go back to the size before Allot's last resize as far as the room allows (a step down
    /// after a raise), and resize no more in this run.
    Keep,
    /// Pin this job's size at `cores` and `ram_mb` (default: what the lease asked for): every
    /// later run reserves it and is never lowered, and this run takes it as far as the room
    /// allows.
    Pin,
}

impl From<AnswerParam> for ResizeAnswer {
    fn from(answer: AnswerParam) -> Self {
        match answer {
            AnswerParam::More => Self::More,
            AnswerParam::Keep => Self::Keep,
            AnswerParam::Pin => Self::Pin,
        }
    }
}

/// Parameters of `answer_resize`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct AnswerParams {
    /// The running lease Allot resized, as the notice or `list_leases` names it.
    pub lease_id: i64,
    /// The answer.
    pub answer: AnswerParam,
    /// For `more`, the cores to grow to; for `pin`, the cores to pin. Ignored for `keep`.
    #[serde(default)]
    pub cores: Option<f32>,
    /// For `more`, the RAM to grow to, in MB; for `pin`, the RAM to pin. Ignored for `keep`.
    #[serde(default)]
    pub ram_mb: Option<u64>,
}

/// Parameters of `list_leases`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct ListLeasesParams {
    /// Include other sessions' leases (default: only this session's).
    #[serde(default)]
    pub all_sessions: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(cores: Option<f32>, ram_mb: Option<u64>) -> ProfileParams {
        ProfileParams {
            cores,
            ram_mb,
            ..ProfileParams::default()
        }
    }

    #[test]
    fn test_to_spec_class_only() {
        let params = ProfileParams {
            class: Some(ClassParam::GpuHeavy),
            ..ProfileParams::default()
        };
        assert_eq!(params.to_spec(), Ok(ProfileSpec::Class(JobClass::GpuHeavy)));
    }

    #[test]
    fn test_to_spec_custom_fills_defaults() {
        let spec = custom(Some(4.0), Some(2_048)).to_spec().unwrap();
        let expected = JobProfile {
            cores: 4.0,
            ram_mb: 2_048,
            gpu_pct: 0.0,
            vram_mb: 0,
            est_secs: DEFAULT_EST_SECS,
        };
        assert_eq!(spec, ProfileSpec::Custom(expected));
    }

    #[test]
    fn test_to_spec_rejects_ambiguous_or_incomplete_input() {
        assert!(
            ProfileParams::default()
                .to_spec()
                .unwrap_err()
                .contains("give `class`")
        );
        assert!(
            custom(Some(4.0), None)
                .to_spec()
                .unwrap_err()
                .contains("ram_mb")
        );
        let both = ProfileParams {
            class: Some(ClassParam::CpuHeavy),
            ..custom(Some(4.0), Some(1))
        };
        assert!(both.to_spec().unwrap_err().contains("not several"));
        let class_and_preset = ProfileParams {
            class: Some(ClassParam::CpuHeavy),
            preset: Some("quick".into()),
            ..ProfileParams::default()
        };
        assert!(
            class_and_preset
                .to_spec()
                .unwrap_err()
                .contains("not several")
        );
    }

    #[test]
    fn test_to_spec_preset_by_name() {
        let params = ProfileParams {
            preset: Some(" cpu_small ".into()),
            ..ProfileParams::default()
        };
        assert_eq!(
            params.to_spec(),
            Ok(ProfileSpec::Preset("cpu_small".into()))
        );
    }

    #[test]
    fn test_acquire_params_parse_flattened_profile() {
        let params: AcquireParams = serde_json::from_str(
            r#"{"class":"cpu_heavy","kind":"benchmark_exclusive","label":"cargo bench"}"#,
        )
        .unwrap();
        assert_eq!(params.profile.class, Some(ClassParam::CpuHeavy));
        assert_eq!(params.kind, KindParam::BenchmarkExclusive);
        assert_eq!(params.wait_secs, None);
    }

    #[test]
    fn test_min_cores_goes_with_a_class_and_does_not_make_a_custom_profile() {
        let params: CanFitParams =
            serde_json::from_str(r#"{"class":"cpu_heavy","min_cores":2.5}"#).unwrap();
        assert_eq!(params.profile.min_cores, Some(2.5));
        assert_eq!(
            params.profile.to_spec(),
            Ok(ProfileSpec::Class(JobClass::CpuHeavy))
        );
    }

    #[test]
    fn test_min_ram_goes_with_a_class_and_does_not_make_a_custom_profile() {
        let params: CanFitParams =
            serde_json::from_str(r#"{"class":"cpu_heavy","min_ram_mb":2048}"#).unwrap();
        assert_eq!(params.profile.min_ram_mb, Some(2_048));
        assert_eq!(
            params.profile.to_spec(),
            Ok(ProfileSpec::Class(JobClass::CpuHeavy))
        );
    }

    #[test]
    fn test_acquire_params_schema_lists_flattened_fields() {
        let schema = serde_json::to_value(schemars::schema_for!(AcquireParams)).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        for field in [
            "lease_id",
            "class",
            "cores",
            "ram_mb",
            "kind",
            "label",
            "cwd",
            "wait_secs",
            "min_cores",
            "min_ram_mb",
        ] {
            assert!(properties.contains_key(field), "{field} missing: {schema}");
        }
    }
}
