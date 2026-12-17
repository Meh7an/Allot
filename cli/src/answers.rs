//! `allot answer` and `allot pins`: answers to a resize and the jobs whose size is pinned, from
//! a terminal. Both act as the user, as the panels do.

use allot_client::BlockingClient;
use allot_shared::{
    api::{AnswerRequest, AnswerResponse, ResizeAnswer, SettingsPatch},
    config::{Config, ResizePin},
    config_write::{self, Change},
    paths::Paths,
    types::{LeaseId, ResizeHold, size_text},
};
use anyhow::{Context, bail};

use crate::output::print_json;

/// An answer as the command line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum AnswerArg {
    /// Grow to --cores and --ram-mb (default: what the lease asked for) as far as free room
    /// allows, and resize no more in this run.
    More,
    /// Go back to the size before allotd's last resize, and resize no more in this run.
    Keep,
    /// Pin the job at --cores and --ram-mb (default: what the lease asked for): later runs
    /// reserve them and are never lowered.
    Pin,
}

impl From<AnswerArg> for ResizeAnswer {
    fn from(answer: AnswerArg) -> Self {
        match answer {
            AnswerArg::More => Self::More,
            AnswerArg::Keep => Self::Keep,
            AnswerArg::Pin => Self::Pin,
        }
    }
}

/// Answers a resize of the running lease `id` as the user; its session is told of any resize
/// the answer makes.
///
/// # Errors
///
/// Fails when allotd cannot be reached or refuses the answer.
pub fn answer(
    id: i64,
    answer: AnswerArg,
    cores: Option<f32>,
    ram_mb: Option<u64>,
    json: bool,
) -> anyhow::Result<()> {
    let client = BlockingClient::discover(true)?;
    let request = AnswerRequest {
        answer: answer.into(),
        cores,
        ram_mb,
    };
    let response = client.answer(LeaseId(id), None, &request)?;
    if json {
        return print_json(&response);
    }
    anstream::print!("{}", format_answer(&response));
    Ok(())
}

/// Lists the pinned jobs of the config file, or the empty list without one.
///
/// # Errors
///
/// Fails when the home directory is unknown or the config file is invalid.
pub fn pins(json: bool) -> anyhow::Result<()> {
    let paths = Paths::from_env()?;
    let config = Config::load(&paths.config_file())?;
    if json {
        return print_json(&config.resize.pins);
    }
    anstream::print!("{}", format_pins(&config.resize.pins));
    Ok(())
}

/// Pins `job` at `cores` and, when given, `ram_mb`, or changes its pin, through allotd. A pin
/// keeps the RAM it has when none is given.
///
/// # Errors
///
/// Fails when the config file cannot be read or allotd refuses the change.
pub fn set_pin(job: &str, cores: f32, ram_mb: Option<u64>) -> anyhow::Result<()> {
    let mut pinned_ram_mb = ram_mb;
    change_pins(|pins| {
        match pins.iter_mut().find(|pin| pin.job == job) {
            Some(pin) => {
                pin.cores = cores;
                pin.ram_mb = ram_mb.or(pin.ram_mb);
                pinned_ram_mb = pin.ram_mb;
            }
            None => pins.push(ResizePin {
                job: job.to_owned(),
                cores,
                ram_mb,
            }),
        }
        Ok(())
    })?;
    anstream::println!("{job} pinned at {}", size_text(cores, pinned_ram_mb));
    Ok(())
}

/// Removes the pin of `job` through allotd, so its leases are resized again.
///
/// # Errors
///
/// Fails when no pin names `job`, the config file cannot be read, or allotd refuses the change.
pub fn remove_pin(job: &str) -> anyhow::Result<()> {
    change_pins(|pins| {
        let before = pins.len();
        pins.retain(|pin| pin.job != job);
        if pins.len() == before {
            bail!("no pin for `{job}`; `allot pins` lists them");
        }
        Ok(())
    })?;
    anstream::println!("{job} is no longer pinned");
    Ok(())
}

/// Reads the pins of the config file, lets `change` edit them, and has allotd, the file's only
/// writer, write them while the file is still as read.
fn change_pins(
    change: impl FnOnce(&mut Vec<ResizePin>) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let paths = Paths::from_env()?;
    let path = paths.config_file();
    let snapshot =
        config_write::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let config = Config::from_toml(&snapshot.text)?;
    let mut pins = config.resize.pins;
    change(&mut pins)?;
    let client = BlockingClient::discover(true)?;
    client.change_settings(&SettingsPatch {
        revision: snapshot.revision,
        changes: vec![Change::SetPins { pins }],
    })?;
    Ok(())
}

fn format_answer(response: &AnswerResponse) -> String {
    let lease = &response.lease;
    let (id, held) = (lease.id.0, lease.profile);
    let mut text = match &response.resize {
        Some(resize) => format!("lease {id} resized {}: {}\n", resize.change(), lease.label),
        None => format!(
            "lease {id} keeps {}: {}\n",
            size_text(held.cores, Some(held.ram_mb)),
            lease.label
        ),
    };
    if let Some(pin) = &response.pin {
        text.push_str(&format!(
            "pinned {} at {}; later runs reserve it and are never lowered\n",
            pin.job,
            size_text(pin.cores, pin.ram_mb)
        ));
    } else if lease.resize_hold == Some(ResizeHold::Held) {
        text.push_str("not resized again in this run\n");
    }
    text
}

fn format_pins(pins: &[ResizePin]) -> String {
    if pins.is_empty() {
        return "no job is pinned\n".to_owned();
    }
    pins.iter()
        .map(|pin| {
            let ram = pin
                .ram_mb
                .map_or_else(String::new, |mb| format!("{mb} MB  "));
            format!("{:>6.1} cores  {ram}{}\n", pin.cores, pin.job)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{
        Holder, JobProfile, Lease, LeaseKind, LeaseResize, LeaseState, ResizeCause, SessionKey,
    };

    use super::*;

    fn running(cores: f32, resize_hold: Option<ResizeHold>) -> Lease {
        Lease {
            id: LeaseId(42),
            holder: Holder {
                session: SessionKey("s".into()),
                pid: 60_012,
                pid_start_time: 1,
            },
            kind: LeaseKind::Normal,
            state: LeaseState::Active,
            class: None,
            profile: JobProfile {
                cores,
                ram_mb: 4_096,
                gpu_pct: 0.0,
                vram_mb: 0,
                est_secs: 300,
            },
            label: "cargo test".into(),
            cwd: String::new(),
            requested_at_ms: 1_000,
            granted_at_ms: Some(1_000),
            ended_at_ms: None,
            expires_at_ms: 60_000,
            end_cause: None,
            bindings: Vec::new(),
            asked_cores: Some(8.0),
            asked_ram_mb: None,
            min_cores: Some(2.0),
            min_ram_mb: None,
            declared_cores: None,
            resizes: Vec::new(),
            resize_hold,
            isolation: None,
            automatic: None,
        }
    }

    #[test]
    fn test_format_answer_names_the_resize_and_the_hold() {
        let more = AnswerResponse {
            lease: running(8.0, Some(ResizeHold::Held)),
            resize: Some(LeaseResize {
                at_ms: 2_000,
                from_cores: 3.5,
                to_cores: 8.0,
                cause: ResizeCause::AskedMore,
                measured_cores: None,
                from_ram_mb: None,
                to_ram_mb: None,
                measured_ram_mb: None,
            }),
            pin: None,
        };
        assert_eq!(
            format_answer(&more),
            "lease 42 resized from 3.5 to 8.0 cores: cargo test\nnot resized again in this run\n"
        );
        let pinned = AnswerResponse {
            lease: running(3.5, Some(ResizeHold::Pinned)),
            resize: None,
            pin: Some(ResizePin {
                job: "cargo test|".into(),
                cores: 8.0,
                ram_mb: Some(6_144),
            }),
        };
        assert_eq!(
            format_answer(&pinned),
            "lease 42 keeps 3.5 cores and 4096 MB of RAM: cargo test\npinned cargo test| at 8.0 \
             cores and 6144 MB of RAM; later runs reserve it and are never lowered\n"
        );
    }

    #[test]
    fn test_format_pins_lists_cores_then_job_or_says_none() {
        assert_eq!(format_pins(&[]), "no job is pinned\n");
        let pins = [
            ResizePin {
                job: r"cargo test|e:\app".into(),
                cores: 6.0,
                ram_mb: None,
            },
            ResizePin {
                job: "pnpm build|/web".into(),
                cores: 12.5,
                ram_mb: Some(8_192),
            },
        ];
        assert_eq!(
            format_pins(&pins),
            "   6.0 cores  cargo test|e:\\app\n  12.5 cores  8192 MB  pnpm build|/web\n"
        );
    }
}
