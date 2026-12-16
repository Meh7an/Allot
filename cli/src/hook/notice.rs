//! What the hooks tell Claude, each exactly once: the user's kills and removals, heavy work
//! the session ran with no lease, leases allotd resized to what they used, and the user's
//! answers to those resizes.
//!
//! The text states facts only. How to react (ask retry or skip, say the request was cancelled,
//! take a lease) is in the resource-guard skill, because imperatives injected into a tool result
//! can trip prompt-injection defenses.

use std::{fmt::Write as _, time::Duration};

use allot_shared::{
    types::{LeaseResize, ResizeCause, SessionKey},
    ui::{NoticeKind, NoticeLease, SessionNotice, UnleasedLoad},
};

use super::HookDaemon;
use crate::status::{duration, now_ms};

/// The text for the session's undelivered notices, or `None` when there is nothing new to tell
/// or the daemon cannot be asked. Each notice is marked delivered before it is included, and
/// one another channel already delivered is left out. `current` is the hook's own tool call,
/// and `failed` says whether that call failed; a hook with no tool call passes `None`.
/// `window` is `resize.window_secs`, the stretch a resize measured.
pub fn deliver(
    daemon: &impl HookDaemon,
    session: &SessionKey,
    current: Option<&str>,
    failed: bool,
    window: Duration,
) -> Option<String> {
    let notices = daemon.notices(session).ok()?;
    let now_ms = now_ms();
    let lines: Vec<String> = notices
        .iter()
        .filter(|notice| daemon.mark_delivered(notice.id, session).unwrap_or(false))
        .filter_map(|notice| describe(notice, current, failed, window, now_ms))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// One notice as a sentence for Claude, or `None` for a notice that lacks what its kind needs.
pub fn describe(
    notice: &SessionNotice,
    current: Option<&str>,
    failed: bool,
    window: Duration,
    now_ms: i64,
) -> Option<String> {
    match notice.kind {
        NoticeKind::Killed | NoticeKind::Removed => {
            let lease = notice.lease.as_ref()?;
            let (command, id) = (&lease.command, lease.lease_id.0);
            if notice.kind == NoticeKind::Removed {
                return Some(format!(
                    "The user removed the queued request for `{command}` (lease {id}) in Allot; \
                     it did not run."
                ));
            }
            let this_call = current.is_some() && lease.tool_use_id.as_deref() == current;
            let mut text = if this_call {
                format!("The user stopped this command (`{command}`, lease {id}) in Allot")
            } else {
                format!("The user stopped `{command}` (lease {id}) in Allot")
            };
            if this_call && failed {
                text.push_str("; the exit code comes from that, not from the command itself");
            }
            text.push_str(". They have not said whether to retry or skip.");
            Some(text)
        }
        NoticeKind::UnleasedLoad => {
            Some(unleased_text(notice.at_ms, notice.load.as_ref()?, now_ms))
        }
        NoticeKind::Resized => {
            let resize = notice.resize.as_ref()?;
            let lease = notice.lease.as_ref()?;
            match resize.cause {
                ResizeCause::MeasuredBelow | ResizeCause::MeasuredAbove => {
                    Some(resized_text(lease, resize, window))
                }
                _ => answered_text(lease, resize),
            }
        }
        _ => None,
    }
}

fn resized_text(lease: &NoticeLease, resize: &LeaseResize, window: Duration) -> String {
    let verb = |grew| if grew { "raised" } else { "lowered" };
    let cores_grew = resize.to_cores > resize.from_cores;
    let ram_grew = resize.to_ram_mb > resize.from_ram_mb;
    // One check may lower one resource and raise the other.
    let (leading_grew, change) = match (resize.cores_change(), resize.ram_change()) {
        (Some(cores), Some(ram)) if cores_grew != ram_grew => (
            cores_grew,
            format!("{cores} and {} it {ram}", verb(ram_grew)),
        ),
        _ => (cores_grew || ram_grew, resize.change()),
    };
    let mut text = format!(
        "Allot {} lease {} (`{}`) {change}",
        verb(leading_grew),
        lease.lease_id.0,
        lease.command,
    );
    let cores = resize
        .measured_cores
        .map(|cores| format!("about {cores:.1} cores"));
    let ram = resize
        .measured_ram_mb
        .map(|mb| format!("up to {mb} MB of RAM"));
    let measured: Vec<String> = [cores, ram].into_iter().flatten().collect();
    if !measured.is_empty() {
        // Writing to a String cannot fail.
        let _ = write!(
            text,
            ": it used {} for the last {}",
            measured.join(" and "),
            span(window)
        );
    }
    text.push_str(". The command keeps running and nothing needs doing.");
    text
}

/// The user's answer to a resize, which changed the lease's size; `None` for a cause this build
/// does not know.
fn answered_text(lease: &NoticeLease, resize: &LeaseResize) -> Option<String> {
    let (id, command) = (lease.lease_id.0, &lease.command);
    let asked = match (resize.cores_change(), resize.ram_change()) {
        (None, Some(_)) => "RAM",
        (Some(_), Some(_)) => "cores and RAM",
        _ => "cores",
    };
    let change = resize.change();
    let text = match resize.cause {
        ResizeCause::AskedMore => format!(
            "The user asked Allot for more {asked} for lease {id} (`{command}`), which went \
             {change}; Allot does not resize it again in this run."
        ),
        ResizeCause::Kept => format!(
            "The user kept the size of lease {id} (`{command}`) in Allot, which went back \
             {change}; Allot does not resize it again in this run."
        ),
        ResizeCause::Pinned => format!(
            "The user pinned the size of this job in Allot: lease {id} (`{command}`) went \
             {change}, and later runs reserve the pinned size and are never lowered."
        ),
        _ => return None,
    };
    Some(format!(
        "{text} The command keeps running and nothing needs doing."
    ))
}

/// `2 min` for whole minutes, else as [`duration`] writes it.
fn span(window: Duration) -> String {
    let secs = window.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        duration(i64::try_from(window.as_millis()).unwrap_or(i64::MAX))
    }
}

fn unleased_text(raised_at_ms: i64, load: &UnleasedLoad, now_ms: i64) -> String {
    let mut text = format!(
        "Allot saw this session keep about {:.1} cores busy with no active lease for {}, \
         starting {} ago",
        load.cores,
        duration(raised_at_ms.saturating_sub(load.since_ms)),
        duration(now_ms.saturating_sub(load.since_ms)),
    );
    if let Some(process) = &load.busiest {
        // Writing to a String cannot fail.
        let _ = write!(
            text,
            "; its busiest process was `{}` (pid {})",
            process.name, process.pid
        );
    }
    text.push('.');
    text
}

#[cfg(test)]
mod tests {
    use allot_shared::types::{EndCause, NoticeId};

    use super::*;
    use crate::hook::test_support::{
        FakeDaemon, NOTICE_AT_MS, notice, resized_notice, unleased_notice,
    };

    const WINDOW: Duration = Duration::from_secs(120);

    fn text(notice: &SessionNotice, current: Option<&str>, failed: bool) -> String {
        describe(notice, current, failed, WINDOW, NOTICE_AT_MS).unwrap()
    }

    #[test]
    fn test_describe_kill_of_another_call_names_command_and_lease() {
        let killed = notice(42, EndCause::Killed, Some("toolu_a"));
        let line = text(&killed, None, false);
        assert_eq!(
            line,
            "The user stopped `cargo build` (lease 42) in Allot. They have not \
             said whether to retry or skip."
        );
        assert_eq!(text(&killed, Some("toolu_b"), true), line);
    }

    #[test]
    fn test_describe_kill_of_the_failed_call_explains_the_exit_code() {
        let line = text(
            &notice(42, EndCause::Killed, Some("toolu_a")),
            Some("toolu_a"),
            true,
        );
        assert_eq!(
            line,
            "The user stopped this command (`cargo build`, lease 42) in Allot; \
             the exit code comes from that, not from the command itself. They have not said \
             whether to retry or skip."
        );
    }

    #[test]
    fn test_describe_kill_of_a_call_that_succeeded_says_this_command_only() {
        let line = text(
            &notice(42, EndCause::Killed, Some("toolu_a")),
            Some("toolu_a"),
            false,
        );
        assert!(line.starts_with("The user stopped this command"), "{line}");
        assert!(!line.contains("exit code"), "{line}");
    }

    #[test]
    fn test_describe_kill_without_binding_never_matches_a_call() {
        let line = text(&notice(42, EndCause::Killed, None), None, true);
        assert!(line.starts_with("The user stopped `cargo build`"), "{line}");
    }

    #[test]
    fn test_describe_removal_says_it_did_not_run() {
        assert_eq!(
            text(&notice(43, EndCause::Removed, None), None, false),
            "The user removed the queued request for `cargo build` (lease 43) in Allot; it \
             did not run."
        );
    }

    #[test]
    fn test_describe_unleased_load_gives_cores_span_age_and_busiest_process() {
        let raised = unleased_notice(7, true);
        let later = describe(&raised, None, false, WINDOW, NOTICE_AT_MS + 120_000).unwrap();
        assert_eq!(
            later,
            "Allot saw this session keep about 3.5 cores busy with no active lease for \
             1m 15s, starting 3m 15s ago; its busiest process was `python.exe` (pid 4120)."
        );
        assert_eq!(
            text(&unleased_notice(7, false), None, false),
            "Allot saw this session keep about 3.5 cores busy with no active lease for \
             1m 15s, starting 1m 15s ago."
        );
    }

    #[test]
    fn test_describe_lowering_names_the_lease_the_sizes_and_the_measured_use() {
        assert_eq!(
            text(&resized_notice(8, 42), None, false),
            "Allot lowered lease 42 (`cargo build`) from 8.0 to 3.5 cores: it used about 2.6 \
             cores for the last 2 min. The command keeps running and nothing needs doing."
        );
        let odd = describe(
            &resized_notice(8, 42),
            None,
            false,
            Duration::from_secs(90),
            NOTICE_AT_MS,
        )
        .unwrap();
        assert!(odd.contains("for the last 1m 30s."), "{odd}");
        let mut unmeasured = resized_notice(8, 42);
        if let Some(resize) = &mut unmeasured.resize {
            resize.measured_cores = None;
        }
        assert_eq!(
            text(&unmeasured, None, false),
            "Allot lowered lease 42 (`cargo build`) from 8.0 to 3.5 cores. The command keeps \
             running and nothing needs doing."
        );
    }

    #[test]
    fn test_describe_a_resize_of_ram_names_it_alone_or_beside_the_cores() {
        let mut both = resized_notice(8, 42);
        if let Some(resize) = &mut both.resize {
            resize.from_ram_mb = Some(5_632);
            resize.to_ram_mb = Some(2_048);
            resize.measured_ram_mb = Some(900);
        }
        assert_eq!(
            text(&both, None, false),
            "Allot lowered lease 42 (`cargo build`) from 8.0 to 3.5 cores and from 5632 to \
             2048 MB of RAM: it used about 2.6 cores and up to 900 MB of RAM for the last 2 min. \
             The command keeps running and nothing needs doing."
        );
        if let Some(resize) = &mut both.resize {
            resize.to_cores = 8.0;
            resize.measured_cores = None;
        }
        assert_eq!(
            text(&both, None, false),
            "Allot lowered lease 42 (`cargo build`) from 5632 to 2048 MB of RAM: it used up to \
             900 MB of RAM for the last 2 min. The command keeps running and nothing needs doing."
        );
    }

    #[test]
    fn test_describe_a_grow_of_ram_alone_or_beside_fewer_cores() {
        let mut grown = resized_notice(8, 42);
        if let Some(resize) = &mut grown.resize {
            resize.cause = ResizeCause::MeasuredAbove;
            resize.from_ram_mb = Some(2_048);
            resize.to_ram_mb = Some(4_096);
            resize.measured_ram_mb = Some(3_200);
        }
        assert_eq!(
            text(&grown, None, false),
            "Allot lowered lease 42 (`cargo build`) from 8.0 to 3.5 cores and raised it from 2048 \
             to 4096 MB of RAM: it used about 2.6 cores and up to 3200 MB of RAM for the last \
             2 min. The command keeps running and nothing needs doing."
        );
        if let Some(resize) = &mut grown.resize {
            resize.to_cores = 8.0;
            resize.measured_cores = None;
        }
        assert_eq!(
            text(&grown, None, false),
            "Allot raised lease 42 (`cargo build`) from 2048 to 4096 MB of RAM: it used up to \
             3200 MB of RAM for the last 2 min. The command keeps running and nothing needs doing."
        );
        if let Some(resize) = &mut grown.resize {
            resize.cause = ResizeCause::AskedMore;
        }
        assert_eq!(
            text(&grown, None, false),
            "The user asked Allot for more RAM for lease 42 (`cargo build`), which went from 2048 \
             to 4096 MB of RAM; Allot does not resize it again in this run. The command keeps \
             running and nothing needs doing."
        );
    }

    #[test]
    fn test_describe_growth_names_the_lease_the_sizes_and_the_measured_use() {
        let mut grown = resized_notice(8, 42);
        if let Some(resize) = &mut grown.resize {
            resize.cause = ResizeCause::MeasuredAbove;
            resize.from_cores = 3.5;
            resize.to_cores = 6.0;
            resize.measured_cores = Some(5.1);
        }
        assert_eq!(
            text(&grown, None, false),
            "Allot raised lease 42 (`cargo build`) from 3.5 to 6.0 cores: it used about 5.1 \
             cores for the last 2 min. The command keeps running and nothing needs doing."
        );
    }

    #[test]
    fn test_describe_the_users_answers_names_the_lease_the_sizes_and_the_hold() {
        let answered = |cause, from_cores, to_cores| {
            let mut notice = resized_notice(8, 42);
            notice.resize = Some(LeaseResize {
                at_ms: NOTICE_AT_MS,
                from_cores,
                to_cores,
                cause,
                measured_cores: None,
                from_ram_mb: None,
                to_ram_mb: None,
                measured_ram_mb: None,
            });
            text(&notice, None, false)
        };
        assert_eq!(
            answered(ResizeCause::AskedMore, 3.5, 10.0),
            "The user asked Allot for more cores for lease 42 (`cargo build`), which went from \
             3.5 to 10.0 cores; Allot does not resize it again in this run. The command keeps \
             running and nothing needs doing."
        );
        assert_eq!(
            answered(ResizeCause::Kept, 3.5, 8.0),
            "The user kept the size of lease 42 (`cargo build`) in Allot, which went back from \
             3.5 to 8.0 cores; Allot does not resize it again in this run. The command keeps \
             running and nothing needs doing."
        );
        assert_eq!(
            answered(ResizeCause::Pinned, 3.5, 6.0),
            "The user pinned the size of this job in Allot: lease 42 (`cargo build`) went from \
             3.5 to 6.0 cores, and later runs reserve the pinned size and are never lowered. \
             The command keeps running and nothing needs doing."
        );
    }

    #[test]
    fn test_describe_resize_without_its_details_says_nothing() {
        let mut bare = resized_notice(8, 42);
        bare.resize = None;
        assert_eq!(describe(&bare, None, false, WINDOW, NOTICE_AT_MS), None);
        let mut bare = resized_notice(8, 42);
        bare.lease = None;
        assert_eq!(describe(&bare, None, false, WINDOW, NOTICE_AT_MS), None);
    }

    #[test]
    fn test_describe_notice_without_its_details_says_nothing() {
        let mut bare = notice(42, EndCause::Killed, None);
        bare.lease = None;
        assert_eq!(describe(&bare, None, false, WINDOW, NOTICE_AT_MS), None);
        let mut bare = unleased_notice(7, true);
        bare.load = None;
        assert_eq!(describe(&bare, None, false, WINDOW, NOTICE_AT_MS), None);
    }

    #[test]
    fn test_deliver_joins_notices_marks_them_and_tells_once() {
        let daemon = FakeDaemon {
            notices: vec![
                notice(42, EndCause::Killed, None),
                notice(43, EndCause::Removed, None),
                unleased_notice(44, true),
            ],
            ..FakeDaemon::default()
        };
        let session = SessionKey("s".into());
        let told = deliver(&daemon, &session, None, false, WINDOW).unwrap();
        let lines: Vec<&str> = told.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("lease 42"), "{told}");
        assert!(lines[2].starts_with("Allot saw this session"), "{told}");
        assert_eq!(
            daemon.delivered(),
            [NoticeId(42), NoticeId(43), NoticeId(44)]
        );
        assert_eq!(deliver(&daemon, &session, None, false, WINDOW), None);
    }

    #[test]
    fn test_deliver_leaves_out_notices_another_channel_delivered() {
        let daemon = FakeDaemon {
            notices: vec![
                notice(42, EndCause::Killed, None),
                notice(43, EndCause::Removed, None),
            ],
            taken_elsewhere: vec![NoticeId(42)],
            ..FakeDaemon::default()
        };
        let told = deliver(&daemon, &SessionKey("s".into()), None, false, WINDOW).unwrap();
        assert!(
            !told.contains("lease 42") && told.contains("lease 43"),
            "{told}"
        );
    }

    #[test]
    fn test_deliver_with_the_daemon_down_tells_nothing() {
        let daemon = FakeDaemon {
            notices: vec![notice(42, EndCause::Killed, None)],
            down: true,
            ..FakeDaemon::default()
        };
        assert_eq!(
            deliver(&daemon, &SessionKey("s".into()), None, false, WINDOW),
            None
        );
    }
}
