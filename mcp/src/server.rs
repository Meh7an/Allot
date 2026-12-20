//! The MCP server and its six tools.

use std::sync::Arc;

use allot_client::ClientError;
use allot_shared::{
    api::{
        AcquireRequest, AnswerRequest, AnswerResponse, CanFitRequest, LeaseQuery, NextReservation,
        REASON_BEYOND_LEASES, RunReport, Verdict,
    },
    config::ResizePin,
    types::{
        EndCause, Holder, JobProfile, Lease, LeaseId, LeaseKind, LeaseResize, LeaseState,
        NoiseReport, ResizeHold, size_text,
    },
};
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use serde::Serialize;

use crate::{
    daemon::DaemonApi,
    held::HeldLeases,
    params::{
        AcquireParams, AnswerParams, CanFitParams, DEFAULT_WAIT_SECS, ListLeasesParams,
        ReleaseParams,
    },
    summary::SnapshotSummary,
};

const INSTRUCTIONS: &str = "Coordinates heavy jobs between Claude sessions on this machine. \
Before a heavy command (builds, test suites, training, rendering, benchmarks), call \
acquire_lease with a class or profile and the command as label; run the command only once \
the lease is active, then call release_lease. Use system_snapshot and can_fit to judge the \
machine, and kind benchmark_exclusive when measurements must not be disturbed. Leases are \
kept alive automatically and released when the session ends.";

/// Added to the instructions while `hook.automatic_leases` is on. The rule and the skill stay
/// explicit-first unless this paragraph is there, so an Allot without the feature, or with the
/// setting off, behaves as it always did.
const AUTOMATIC_INSTRUCTIONS: &str = " Automatic leases are on, which changes the first rule: \
do not call acquire_lease for a heavy command the hook recognises; run it, and Allot takes the \
lease and ends it with the command. Call acquire_lease first for benchmarks, a custom size, a \
preset or a pin, and for heavy work the rules do not recognise (scripts, ninja, make -j, docker \
build). If the hook blocks a command and names a queued lease_id, tell the user in one line, \
wait with acquire_lease and only that lease_id, then run the same command again. Never call \
release_lease for it. If the request was removed, do not run the command; say it was cancelled.";

/// The server instructions, for a session whose `hook.automatic_leases` is `automatic`.
fn instructions(automatic: bool) -> String {
    if automatic {
        format!("{INSTRUCTIONS}{AUTOMATIC_INSTRUCTIONS}")
    } else {
        INSTRUCTIONS.to_owned()
    }
}

/// The tools of one Claude session, backed by the daemon through `C`.
pub struct AllotServer<C: DaemonApi> {
    client: Arc<C>,
    holder: Holder,
    held: Arc<HeldLeases>,
    /// The session's working directory, for requests that name none.
    cwd: String,
    /// Whether `hook.automatic_leases` was on when the server started.
    automatic_leases: bool,
    tool_router: ToolRouter<Self>,
}

/// What `acquire_lease` reports.
#[derive(Debug, Serialize)]
struct AcquireOutcome {
    lease_id: i64,
    state: LeaseState,
    kind: LeaseKind,
    profile: JobProfile,
    label: String,
    /// Why the lease ended, when it did without starting or while it waited.
    #[serde(skip_serializing_if = "Option::is_none")]
    end_cause: Option<EndCause>,
    verdict: Verdict,
    next_step: String,
}

/// What a session should do about a lease Allot took for a command it blocked. The command's
/// rerun takes the lease over once it is active.
const HANDED_OVER_QUEUED: &str = "Still queued and keeping its place for the command Allot \
    blocked. Call acquire_lease with this lease_id to keep waiting. Once it is active, run that \
    command again; Allot ends the lease when the command ends, so do not call release_lease for \
    it. Call release_lease only to give up without running the command.";

/// What a session should do about a queued lease for a blocked command that no lease ending would
/// make room for.
const HANDED_OVER_BEYOND_LEASES: &str = "Still queued, and no lease ending would make room: only \
    something outside Allot freeing resources can, unless the request is larger than this \
    machine. Tell the user in one line what verdict.reasons says is in the way. Then call \
    acquire_lease with this lease_id to keep waiting, or release_lease to give up without running \
    the command. Once it is active, run the blocked command again; Allot ends the lease when the \
    command ends, so do not call release_lease for it then.";

/// What a session should do about a lease Allot took for a command it blocked, now that it is
/// active: the lease belongs to the command's rerun, and ends with it.
const HANDED_OVER_ACTIVE: &str = "Run the command Allot blocked again now: that run takes this \
    lease over, and Allot ends it when the command ends. Do not call release_lease for it. Call \
    release_lease only to give up without running the command.";

/// What a session should do about its lease that ended after it started, with nothing run under
/// it: Allot's hook takes a new lease for the command when it runs again.
const HANDED_OVER_EXPIRED: &str = "Allot ended this lease because the command did not start \
    under it in time. Run the command again: Allot takes a new lease for it, or blocks it again \
    and says what to do.";

/// What a session should do about its queued lease, which is `automatic` when Allot took it for
/// a command it blocked.
fn queued_next_step(verdict: &Verdict, automatic: bool) -> &'static str {
    let beyond_leases = verdict
        .reasons
        .iter()
        .any(|reason| reason == REASON_BEYOND_LEASES);
    if automatic && beyond_leases {
        HANDED_OVER_BEYOND_LEASES
    } else if automatic {
        HANDED_OVER_QUEUED
    } else if beyond_leases {
        "Still queued, and no lease ending would make room: only something outside Allot \
         freeing resources can, unless the request is larger than this machine. Tell the user \
         in one line what verdict.reasons says is in the way. Then call acquire_lease with this \
         lease_id to keep waiting before running the command, or release_lease to give up."
    } else {
        "Still queued and keeping its place. Call acquire_lease with this lease_id \
         to keep waiting before running the command, or release_lease to give up."
    }
}

/// The note of a release that came after an automatic lease ended by itself.
const ALREADY_ENDED: &str =
    "Allot took this lease for one command and had already ended it. Nothing needs doing.";

/// What `release_lease` reports: the lease, what its run used and what the next run would
/// reserve, plus the noise report of a benchmark.
#[derive(Debug, Serialize)]
struct ReleaseOutcome {
    #[serde(flatten)]
    lease: Lease,
    #[serde(skip_serializing_if = "Option::is_none")]
    noise: Option<NoiseReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<RunReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<NextReservation>,
    /// What the user did to the lease, when they stopped it.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

/// What `answer_resize` reports.
#[derive(Debug, Serialize)]
struct AnswerOutcome {
    lease_id: i64,
    /// The cores the lease reserves now.
    cores: f32,
    /// The RAM it reserves now.
    ram_mb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    hold: Option<ResizeHold>,
    /// The resize the answer made, when the size changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    resize: Option<LeaseResize>,
    /// The pin stored for the job, for `pin`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pin: Option<ResizePin>,
    note: String,
}

impl AnswerOutcome {
    fn new(response: AnswerResponse) -> Self {
        let lease = &response.lease;
        let (id, held) = (lease.id.0, lease.profile);
        let size = match &response.resize {
            Some(resize) => format!("Lease {id} went {}.", resize.change()),
            None => format!(
                "Lease {id} keeps {}.",
                size_text(held.cores, Some(held.ram_mb))
            ),
        };
        let hold = match (&response.pin, lease.resize_hold) {
            (Some(pin), _) => format!(
                " Job `{}` is pinned at {}: its later runs reserve that and are never lowered.",
                pin.job,
                size_text(pin.cores, pin.ram_mb)
            ),
            (None, Some(ResizeHold::Held)) => {
                " Allot does not resize it again in this run.".to_owned()
            }
            _ => String::new(),
        };
        Self {
            lease_id: id,
            cores: held.cores,
            ram_mb: held.ram_mb,
            hold: lease.resize_hold,
            resize: response.resize,
            note: format!("{size}{hold}"),
            pin: response.pin,
        }
    }
}

/// What `list_leases` reports.
#[derive(Debug, Serialize)]
struct LeaseList {
    leases: Vec<Lease>,
    /// This session's leases the user stopped or removed that it had not been told about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stopped_by_user: Vec<StoppedLease>,
}

/// One lease the user stopped or removed in Allot.
#[derive(Debug, Serialize)]
struct StoppedLease {
    lease_id: i64,
    label: String,
    end_cause: EndCause,
    note: String,
}

#[tool_router]
impl<C: DaemonApi> AllotServer<C> {
    /// A server acting for `holder`, tracking acquired leases in `held`. Requests without a
    /// working directory get `cwd`.
    pub fn new(client: Arc<C>, holder: Holder, held: Arc<HeldLeases>, cwd: String) -> Self {
        Self {
            client,
            holder,
            held,
            cwd,
            automatic_leases: false,
            tool_router: Self::tool_router(),
        }
    }

    /// Tells the session in the server instructions that automatic leases are on, or leaves
    /// them as they are.
    #[must_use]
    pub fn with_automatic_leases(mut self, on: bool) -> Self {
        self.automatic_leases = on;
        self
    }

    #[tool(
        description = "Current machine load: CPU, memory, each GPU, every Claude session's \
                       usage (is_current marks yours), and load from everything else.",
        annotations(read_only_hint = true)
    )]
    async fn system_snapshot(&self) -> Result<String, String> {
        let snapshot = self.client.snapshot().await.map_err(|e| e.to_string())?;
        to_json(&SnapshotSummary::new(&snapshot, &self.holder.session))
    }

    #[tool(
        description = "Whether a job with this profile could start right now, with the \
                       limiting resources and an estimated wait. With label (the command), \
                       the profile follows what earlier runs of it used. When fewer \
                       cores or less RAM than asked are free but at least min_cores and \
                       min_ram_mb, the reasons say how much it would be granted. Changes \
                       nothing.",
        annotations(read_only_hint = true)
    )]
    async fn can_fit(
        &self,
        Parameters(params): Parameters<CanFitParams>,
    ) -> Result<String, String> {
        let cwd = params
            .label
            .is_some()
            .then(|| self.cwd_or_default(params.cwd));
        let request = CanFitRequest {
            profile: params.profile.to_spec()?,
            kind: params.kind.into(),
            min_cores: params.profile.min_cores,
            min_ram_mb: params.profile.min_ram_mb,
            label: params.label,
            cwd,
        };
        to_json(
            &self
                .client
                .can_fit(&request)
                .await
                .map_err(|e| e.to_string())?,
        )
    }

    #[tool(
        description = "Reserves resources for a heavy command before running it. Waits up \
                          to wait_secs for the lease to start; if it is still queued it keeps \
                          its place, and calling again with its lease_id keeps waiting. Run \
                          the command only when state is active, then call release_lease. \
                          Exception: a lease Allot took for a command it blocked (a handed-over \
                          lease_id) is waited for with only lease_id, and the blocked command \
                          then runs again without release_lease. With automatic leases on (the \
                          server instructions say so), a recognised heavy command needs no call \
                          here; benchmarks, custom sizes, presets, pins and heavy work the rules \
                          do not recognise still do. The reserved profile follows what earlier runs of the same command \
                          used: raised above the class, or lowered after a few runs, never \
                          below a min_cores or min_ram_mb you give. A normal lease may start with \
                          fewer cores than \
                          asked, down to min_cores (by default the class or preset's minimum; \
                          set it lower for parallel work that can start on a few cores, or \
                          to all the cores when fewer would spoil the run); profile.cores is \
                          then the grant and the reasons say \"granted X of Y cores\". RAM \
                          shrinks only when min_ram_mb (or the class or preset) names a \
                          minimum; profile.ram_mb is then the grant and the reasons say \
                          \"granted X of Y GB RAM\": lower the command's -j or \
                          --test-threads to fit it, or if it cannot be narrowed, release and \
                          acquire again as a custom profile with min_ram_mb equal to ram_mb. \
                          GPU, VRAM and benchmarks never shrink. A waiting benchmark reports its \
                          progress in verdict.benchmark."
    )]
    async fn acquire_lease(
        &self,
        Parameters(params): Parameters<AcquireParams>,
    ) -> Result<String, String> {
        let wait_timeout_secs = params.wait_secs.unwrap_or(DEFAULT_WAIT_SECS);
        let response = match params.lease_id {
            Some(id) => self
                .client
                .wait(LeaseId(id), &self.holder.session, wait_timeout_secs)
                .await
                .map_err(|error| {
                    let mut message = error.to_string();
                    if matches!(error, ClientError::Interrupted { .. }) {
                        message.push_str(&format!(
                            ". A restarted allotd keeps the lease: call acquire_lease with only \
                             lease_id {id} again."
                        ));
                    }
                    message
                })?,
            None => {
                if params.label.trim().is_empty() {
                    return Err("give `label`, the command the lease is for".to_owned());
                }
                let request = AcquireRequest {
                    holder: self.holder.clone(),
                    profile: params.profile.to_spec()?,
                    min_cores: params.profile.min_cores,
                    min_ram_mb: params.profile.min_ram_mb,
                    kind: params.kind.into(),
                    label: params.label,
                    cwd: Some(self.cwd_or_default(params.cwd)),
                    wait_timeout_secs,
                    automatic: None,
                };
                self.client.acquire(&request).await.map_err(|error| {
                    let mut message = error.to_string();
                    if matches!(error, ClientError::Interrupted { .. }) {
                        message.push_str(
                            ". The lease may exist anyway: call list_leases, then resume it with \
                             acquire_lease and only its lease_id, or release it. Do not run \
                             the command before a lease is active.",
                        );
                    }
                    message
                })?
            }
        };
        let lease = response.lease;
        let automatic = lease.automatic.is_some();
        let next_step = match lease.state {
            // Allot watches an active automatic lease itself and ends it with its command, so it
            // needs no heartbeat, and nothing here may release it when this server exits.
            LeaseState::Active if automatic => {
                self.held.remove(lease.id);
                HANDED_OVER_ACTIVE.to_owned()
            }
            LeaseState::Active => {
                self.held.insert(lease.id);
                "Run the command now, then call release_lease with this lease_id.".to_owned()
            }
            LeaseState::Queued => {
                self.held.insert(lease.id);
                queued_next_step(&response.verdict, automatic).to_owned()
            }
            _ => {
                self.held.remove(lease.id);
                let action = lease.end_cause.and_then(EndCause::user_action);
                match (lease.end_cause, action) {
                    (Some(EndCause::Removed), Some(action)) => format!(
                        "{} Do not run the command or acquire it again; tell the user in one \
                         line that it was cancelled.",
                        sentence(action)
                    ),
                    (_, Some(action)) => format!(
                        "{} Do not run the command again on your own; ask the user whether to \
                         retry or skip.",
                        sentence(action)
                    ),
                    _ if automatic
                        && lease.state == LeaseState::Expired
                        && lease.granted_at_ms.is_some() =>
                    {
                        HANDED_OVER_EXPIRED.to_owned()
                    }
                    _ if automatic && lease.granted_at_ms.is_some() => ALREADY_ENDED.to_owned(),
                    _ if lease.state == LeaseState::Expired && lease.granted_at_ms.is_some() => {
                        "allotd ended this lease after it started, because nothing ran under it \
                         while the session was idle. The command still needs to run: acquire a \
                         new lease for it (without lease_id), then run it."
                            .to_owned()
                    }
                    _ => "The lease ended before it started; do not run the command.".to_owned(),
                }
            }
        };
        self.mark_told(lease.id, lease.end_cause).await;
        to_json(&AcquireOutcome {
            lease_id: lease.id.0,
            state: lease.state,
            kind: lease.kind,
            profile: lease.profile,
            label: lease.label,
            end_cause: lease.end_cause,
            verdict: response.verdict,
            next_step,
        })
    }

    #[tool(
        description = "Ends a lease once its command has finished (or to give up a queued \
                          one). Releasing an ended lease is harmless. Ending an active lease \
                          returns what its run used (run.used: busy cores and GPU, peak RAM \
                          and VRAM, run time in est_secs) and what the next run of the same \
                          request would reserve (next.profile, with reasons). Ending a \
                          benchmark lease also returns its noise report: load from outside \
                          this session while it ran. A lease with an automatic field ends with \
                          its command by itself: do not release it."
    )]
    async fn release_lease(
        &self,
        Parameters(params): Parameters<ReleaseParams>,
    ) -> Result<String, String> {
        let id = LeaseId(params.lease_id);
        let response = self
            .client
            .release(id, &self.holder.session)
            .await
            .map_err(|e| e.to_string())?;
        self.held.remove(id);
        let note = stopped_note(response.lease.end_cause)
            .or_else(|| response.already_ended.then(|| ALREADY_ENDED.to_owned()));
        self.mark_told(id, response.lease.end_cause).await;
        to_json(&ReleaseOutcome {
            lease: response.lease,
            noise: response.noise,
            run: response.run,
            next: response.next,
            note,
        })
    }

    #[tool(
        description = "Answers Allot's resize of one of this session's running leases. Allot \
                       resizes a long run to what it uses and tells the session; leaving it \
                       unanswered accepts it. more: grow to cores and ram_mb (default: what \
                       the lease asked for) as far as free room allows, for a job about to \
                       get heavier; keep: go back to the size before Allot's last resize, \
                       cores and RAM, which after a raise is a step down; both stop resizing \
                       for the rest of this run. pin: \
                       store cores and ram_mb (default: what the lease asked for) for this \
                       job, so its later runs reserve that and are never lowered, and this \
                       run takes it as far as room allows. Returns the lease's cores and RAM \
                       now and a note."
    )]
    async fn answer_resize(
        &self,
        Parameters(params): Parameters<AnswerParams>,
    ) -> Result<String, String> {
        let request = AnswerRequest {
            answer: params.answer.into(),
            cores: params.cores,
            ram_mb: params.ram_mb,
        };
        let response = self
            .client
            .answer(LeaseId(params.lease_id), &self.holder.session, &request)
            .await
            .map_err(|e| e.to_string())?;
        to_json(&AnswerOutcome::new(response))
    }

    #[tool(
        description = "Active and queued leases: this session's by default, or every \
                       session's with all_sessions. A lease with an automatic field is one \
                       Allot's hook took for a single command; it ends with the command. \
                       stopped_by_user lists this session's leases the user stopped or \
                       removed in Allot since it was last told.",
        annotations(read_only_hint = true)
    )]
    async fn list_leases(
        &self,
        Parameters(params): Parameters<ListLeasesParams>,
    ) -> Result<String, String> {
        let session = (!params.all_sessions).then(|| self.holder.session.clone());
        let mut leases = Vec::new();
        for state in [LeaseState::Active, LeaseState::Queued] {
            let query = LeaseQuery {
                session: session.clone(),
                state: Some(state),
            };
            leases.extend(
                self.client
                    .leases(&query)
                    .await
                    .map_err(|e| e.to_string())?,
            );
        }
        let stopped_by_user = self.untold_stops().await;
        to_json(&LeaseList {
            leases,
            stopped_by_user,
        })
    }
}

impl<C: DaemonApi> AllotServer<C> {
    /// Records that this session was told about the user's kill or removal of lease `id`, so
    /// the hooks do not tell it again. A failure only means a hook repeats it.
    async fn mark_told(&self, id: LeaseId, cause: Option<EndCause>) {
        if !cause.is_some_and(EndCause::is_notice) {
            return;
        }
        if let Err(error) = self.client.mark_delivered(id, &self.holder.session).await {
            eprintln!(
                "allot-mcp: marking the notice of lease {} failed: {error}",
                id.0
            );
        }
    }

    /// This session's kills and removals not told yet, each marked told. Leaves out any that
    /// a hook told in the meantime, and is empty when the daemon cannot be asked.
    async fn untold_stops(&self) -> Vec<StoppedLease> {
        let session = &self.holder.session;
        let notices = match self.client.notices(session).await {
            Ok(notices) => notices,
            Err(error) => {
                eprintln!("allot-mcp: listing notices failed: {error}");
                return Vec::new();
            }
        };
        let mut stopped = Vec::new();
        for notice in notices {
            let Some(note) = stopped_note(Some(notice.cause)) else {
                continue;
            };
            if let Ok(true) = self.client.mark_delivered(notice.lease_id, session).await {
                stopped.push(StoppedLease {
                    lease_id: notice.lease_id.0,
                    label: notice.command,
                    end_cause: notice.cause,
                    note,
                });
            }
        }
        stopped
    }

    /// `cwd` as given, or the session's working directory when it is missing or blank.
    fn cwd_or_default(&self, cwd: Option<String>) -> String {
        cwd.filter(|cwd| !cwd.trim().is_empty())
            .unwrap_or_else(|| self.cwd.clone())
    }
}

#[tool_handler(router = self.tool_router)]
impl<C: DaemonApi> ServerHandler for AllotServer<C> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("allot-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions(self.automatic_leases))
    }
}

/// What the user did to a lease, in words, or `None` for an ordinary end.
fn stopped_note(cause: Option<EndCause>) -> Option<String> {
    let cause = cause?;
    let action = sentence(cause.user_action()?);
    Some(match cause {
        EndCause::Killed => format!("{action} They have not said whether to retry or skip."),
        _ => action,
    })
}

/// `fragment` as a sentence: a capital first letter and a full stop.
fn sentence(fragment: &str) -> String {
    let mut chars = fragment.chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}.", first.to_uppercase(), chars.as_str())
    })
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use allot_shared::{
        api::ResizeAnswer,
        types::{AutomaticCall, SessionKey},
    };
    use serde_json::Value;

    use super::*;
    use crate::{
        params::{AnswerParam, ClassParam, KindParam, ProfileParams},
        test_support::{MockDaemon, holder, lease},
    };

    fn server_with(daemon: MockDaemon) -> (AllotServer<MockDaemon>, Arc<MockDaemon>) {
        let daemon = Arc::new(daemon);
        let server = AllotServer::new(
            daemon.clone(),
            holder("me"),
            Arc::default(),
            r"E:\session".into(),
        );
        (server, daemon)
    }

    fn json(output: Result<String, String>) -> Value {
        serde_json::from_str(&output.unwrap()).unwrap()
    }

    fn acquire(class: ClassParam) -> Parameters<AcquireParams> {
        Parameters(AcquireParams {
            profile: ProfileParams {
                class: Some(class),
                ..ProfileParams::default()
            },
            label: "cargo build --release".into(),
            ..AcquireParams::default()
        })
    }

    #[test]
    fn test_queued_next_step_says_when_no_lease_ending_would_make_room() {
        let verdict = |reason: &str| Verdict {
            fits: false,
            reasons: vec!["RAM: 4096 MB requested, 0 MB free".into(), reason.into()],
            wait_estimate_secs: None,
            benchmark: None,
        };
        assert!(queued_next_step(&verdict(REASON_BEYOND_LEASES), false).contains("Tell the user"));
        assert!(
            !queued_next_step(&verdict("1 lease(s) queued ahead"), false).contains("Tell the user")
        );
    }

    #[test]
    fn test_stopped_note_words_the_users_action_as_allotd_does() {
        assert_eq!(
            stopped_note(Some(EndCause::Removed)).as_deref(),
            Some("The user removed this request from the queue in Allot; it did not run.")
        );
        assert_eq!(
            stopped_note(Some(EndCause::Killed)).as_deref(),
            Some(
                "The user stopped this job in Allot. They have not said whether to retry or \
                 skip."
            )
        );
        assert_eq!(stopped_note(Some(EndCause::Expired)), None);
        assert_eq!(stopped_note(None), None);
    }

    #[tokio::test]
    async fn test_system_snapshot_summarizes_and_marks_this_session() {
        let (server, _) = server_with(MockDaemon::default());
        let summary = json(server.system_snapshot().await);
        assert_eq!(summary["logical_cores"], 16);
        assert_eq!(summary["gpus"][0]["busiest_engine_pct"], 40.0);
        assert_eq!(summary["sessions"][0]["session"], "me");
        assert_eq!(summary["sessions"][0]["is_current"], true);
        assert_eq!(summary["sessions"][1]["is_current"], false);
        assert_eq!(summary["sessions"][0]["processes"], 1);
        assert!(summary.get("per_core_pct").is_none());
    }

    #[tokio::test]
    async fn test_can_fit_passes_the_profile_and_kind() {
        let (server, _) = server_with(MockDaemon::default());
        let params = CanFitParams {
            profile: ProfileParams {
                class: Some(ClassParam::GpuHeavy),
                ..ProfileParams::default()
            },
            kind: KindParam::Normal,
            ..CanFitParams::default()
        };
        let verdict = json(server.can_fit(Parameters(params)).await);
        assert_eq!(verdict["fits"], false);
        assert_eq!(verdict["wait_estimate_secs"], 30);
    }

    #[tokio::test]
    async fn test_can_fit_with_a_label_sends_it_with_the_session_directory() {
        let (server, _) = server_with(MockDaemon::default());
        let cpu = ProfileParams {
            class: Some(ClassParam::CpuHeavy),
            ..ProfileParams::default()
        };
        let labelled = CanFitParams {
            profile: cpu.clone(),
            label: Some("cargo build".into()),
            ..CanFitParams::default()
        };
        let verdict = json(server.can_fit(Parameters(labelled.clone())).await);
        assert_eq!(
            verdict["reasons"][0],
            r"history of cargo build in E:\session"
        );

        let elsewhere = CanFitParams {
            cwd: Some(r"E:\other".into()),
            ..labelled
        };
        let verdict = json(server.can_fit(Parameters(elsewhere)).await);
        assert_eq!(verdict["reasons"][0], r"history of cargo build in E:\other");

        let unlabelled = CanFitParams {
            profile: cpu,
            ..CanFitParams::default()
        };
        let verdict = json(server.can_fit(Parameters(unlabelled)).await);
        assert_eq!(verdict["reasons"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn test_acquire_sends_the_session_directory_unless_given_one() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::CpuHeavy))
            .await
            .unwrap();
        let mut params = acquire(ClassParam::CpuHeavy);
        params.0.cwd = Some(r"E:\other".into());
        server.acquire_lease(params).await.unwrap();
        let mut blank = acquire(ClassParam::CpuHeavy);
        blank.0.cwd = Some("  ".into());
        server.acquire_lease(blank).await.unwrap();

        let cwds = daemon.lease_cwds();
        assert_eq!(cwds, [r"E:\session", r"E:\other", r"E:\session"]);
    }

    #[tokio::test]
    async fn test_acquire_active_lease_is_held_and_explained() {
        let (server, _) = server_with(MockDaemon::default());
        let outcome = json(server.acquire_lease(acquire(ClassParam::CpuHeavy)).await);
        assert_eq!(outcome["state"], "active");
        assert_eq!(outcome["label"], "cargo build --release");
        assert!(
            outcome["next_step"]
                .as_str()
                .unwrap()
                .starts_with("Run the command now")
        );
        assert_eq!(server.held.ids(), [LeaseId(1)]);
    }

    #[tokio::test]
    async fn test_acquire_queued_lease_is_held_and_says_to_wait() {
        let (server, _) = server_with(MockDaemon::default());
        let outcome = json(server.acquire_lease(acquire(ClassParam::GpuHeavy)).await);
        assert_eq!(outcome["state"], "queued");
        assert!(
            outcome["next_step"]
                .as_str()
                .unwrap()
                .contains("acquire_lease with this lease_id")
        );
        assert_eq!(server.held.ids(), [LeaseId(1)]);
    }

    #[tokio::test]
    async fn test_acquire_with_lease_id_resumes_the_queued_lease() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::GpuHeavy))
            .await
            .unwrap();
        let resume = Parameters(AcquireParams {
            lease_id: Some(1),
            ..AcquireParams::default()
        });
        let outcome = json(server.acquire_lease(resume).await);
        assert_eq!(outcome["lease_id"], 1);
        assert_eq!(outcome["state"], "active");
        assert_eq!(daemon.leases_count(), 1);
        assert_eq!(server.held.ids(), [LeaseId(1)]);
    }

    fn resume(id: i64) -> Parameters<AcquireParams> {
        Parameters(AcquireParams {
            lease_id: Some(id),
            ..AcquireParams::default()
        })
    }

    #[tokio::test]
    async fn test_resume_of_a_removed_lease_says_it_did_not_run_and_tells_once() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::GpuHeavy))
            .await
            .unwrap();
        daemon.stop(LeaseId(1), EndCause::Removed);

        let outcome = json(server.acquire_lease(resume(1)).await);
        assert_eq!(outcome["state"], "expired");
        assert_eq!(outcome["end_cause"], "removed");
        let next_step = outcome["next_step"].as_str().unwrap();
        assert!(next_step.contains("it did not run"), "{next_step}");
        assert!(next_step.contains("cancelled"), "{next_step}");
        assert!(server.held.ids().is_empty());
        assert_eq!(daemon.delivered(), [LeaseId(1)]);
    }

    #[tokio::test]
    async fn test_resume_of_a_killed_lease_says_to_ask_retry_or_skip() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::CpuHeavy))
            .await
            .unwrap();
        daemon.stop(LeaseId(1), EndCause::Killed);
        let outcome = json(server.acquire_lease(resume(1)).await);
        assert_eq!(outcome["end_cause"], "killed");
        let next_step = outcome["next_step"].as_str().unwrap();
        assert!(next_step.contains("retry or skip"), "{next_step}");
        assert_eq!(daemon.delivered(), [LeaseId(1)]);
    }

    #[tokio::test]
    async fn test_resume_of_a_lease_ended_after_its_grant_says_to_acquire_again() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::GpuHeavy))
            .await
            .unwrap();
        daemon.expire_unused(LeaseId(1));
        let outcome = json(server.acquire_lease(resume(1)).await);
        assert_eq!(outcome["end_cause"], "expired");
        let next_step = outcome["next_step"].as_str().unwrap();
        assert!(next_step.contains("acquire a new lease"), "{next_step}");
        assert!(server.held.ids().is_empty());

        server
            .acquire_lease(acquire(ClassParam::GpuHeavy))
            .await
            .unwrap();
        daemon.stop(LeaseId(2), EndCause::Expired);
        let outcome = json(server.acquire_lease(resume(2)).await);
        let next_step = outcome["next_step"].as_str().unwrap();
        assert!(next_step.contains("do not run the command"), "{next_step}");
    }

    #[tokio::test]
    async fn test_ordinary_acquire_has_no_cause_and_tells_nothing() {
        let (server, daemon) = server_with(MockDaemon::default());
        let outcome = json(server.acquire_lease(acquire(ClassParam::CpuHeavy)).await);
        assert!(outcome.get("end_cause").is_none());
        assert!(daemon.delivered().is_empty());
    }

    #[tokio::test]
    async fn test_release_of_a_killed_lease_reports_the_kill_and_tells_once() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::CpuHeavy))
            .await
            .unwrap();
        daemon.stop(LeaseId(1), EndCause::Killed);
        let released = json(
            server
                .release_lease(Parameters(ReleaseParams { lease_id: 1 }))
                .await,
        );
        assert_eq!(released["state"], "expired");
        assert_eq!(released["end_cause"], "killed");
        assert!(
            released["note"]
                .as_str()
                .unwrap()
                .starts_with("The user stopped this job")
        );
        assert_eq!(daemon.delivered(), [LeaseId(1)]);
        assert!(server.held.ids().is_empty());
    }

    #[tokio::test]
    async fn test_release_of_an_automatic_lease_that_ended_says_so() {
        let (server, daemon) = server_with(MockDaemon::default());
        let automatic = Some(AutomaticCall::new("toolu_a"));
        daemon.add_lease(Lease {
            automatic,
            ..lease(1, holder("me"), LeaseState::Released)
        });
        daemon.add_lease(lease(2, holder("me"), LeaseState::Released));
        let release = |lease_id| server.release_lease(Parameters(ReleaseParams { lease_id }));
        assert_eq!(json(release(1).await)["note"], ALREADY_ENDED);
        assert!(json(release(2).await).get("note").is_none());
    }

    fn handed_over_lease(id: i64, state: LeaseState) -> Lease {
        Lease {
            automatic: Some(AutomaticCall::new("toolu_blocked")),
            ..lease(id, holder("me"), state)
        }
    }

    #[tokio::test]
    async fn test_resume_of_a_handed_over_lease_keeps_it_then_says_to_rerun_not_release() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(handed_over_lease(1, LeaseState::Queued));
        // Queued: held, so it is kept alive and keeps its place, and Claude is told to rerun.
        server.held.insert(LeaseId(1));
        let queued = queued_next_step(
            &Verdict {
                fits: false,
                reasons: Vec::new(),
                wait_estimate_secs: None,
                benchmark: None,
            },
            true,
        );
        assert_eq!(queued, HANDED_OVER_QUEUED);
        assert!(queued.contains("do not call release_lease"), "{queued}");
        let impossible = Verdict {
            fits: false,
            reasons: vec![REASON_BEYOND_LEASES.to_owned()],
            wait_estimate_secs: None,
            benchmark: None,
        };
        let beyond = queued_next_step(&impossible, true);
        assert!(beyond.contains("Tell the user"), "{beyond}");
        assert!(beyond.contains("run the blocked command again"), "{beyond}");

        // Granted: the command's rerun claims it and Allot ends it, so nothing heartbeats it and
        // Claude is not told to release it.
        let active = json(server.acquire_lease(resume(1)).await);
        assert_eq!(active["state"], "active");
        let next_step = active["next_step"].as_str().unwrap();
        assert_eq!(next_step, HANDED_OVER_ACTIVE);
        assert!(
            !next_step.contains("then call release_lease"),
            "{next_step}"
        );
        assert!(
            next_step.contains("Do not call release_lease"),
            "{next_step}"
        );
        assert!(server.held.ids().is_empty());
    }

    #[tokio::test]
    async fn test_resume_of_a_handed_over_lease_that_ended_does_not_ask_for_a_release() {
        let (server, daemon) = server_with(MockDaemon::default());
        // Ended with its command.
        daemon.add_lease(Lease {
            granted_at_ms: Some(1_000),
            ..handed_over_lease(1, LeaseState::Released)
        });
        let ended = json(server.acquire_lease(resume(1)).await);
        assert_eq!(ended["next_step"], ALREADY_ENDED);
        // Ended unused, after its grant.
        daemon.add_lease(handed_over_lease(2, LeaseState::Queued));
        daemon.expire_unused(LeaseId(2));
        let unused = json(server.acquire_lease(resume(2)).await);
        assert_eq!(unused["next_step"], HANDED_OVER_EXPIRED);
        // Removed by the user while it queued.
        daemon.add_lease(handed_over_lease(3, LeaseState::Queued));
        daemon.stop(LeaseId(3), EndCause::Removed);
        let removed = json(server.acquire_lease(resume(3)).await);
        assert!(removed["next_step"].as_str().unwrap().contains("cancelled"));
        assert!(server.held.ids().is_empty());
    }

    #[tokio::test]
    async fn test_list_leases_reports_untold_stops_once() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));
        daemon.add_lease(lease(2, holder("me"), LeaseState::Queued));
        daemon.add_lease(lease(3, holder("them"), LeaseState::Active));
        daemon.stop(LeaseId(2), EndCause::Removed);
        daemon.stop(LeaseId(3), EndCause::Killed);

        let listed = json(
            server
                .list_leases(Parameters(ListLeasesParams::default()))
                .await,
        );
        assert_eq!(listed["leases"].as_array().unwrap().len(), 1);
        let stopped = listed["stopped_by_user"].as_array().unwrap();
        assert_eq!(stopped.len(), 1);
        assert_eq!(stopped[0]["lease_id"], 2);
        assert_eq!(stopped[0]["end_cause"], "removed");
        assert_eq!(stopped[0]["label"], "cargo build");
        assert_eq!(daemon.delivered(), [LeaseId(2)]);

        let again = json(
            server
                .list_leases(Parameters(ListLeasesParams::default()))
                .await,
        );
        assert!(again.get("stopped_by_user").is_none());
    }

    #[tokio::test]
    async fn test_acquire_new_lease_without_label_is_a_tool_error() {
        let (server, _) = server_with(MockDaemon::default());
        let mut params = acquire(ClassParam::CpuHeavy);
        params.0.label = "  ".into();
        let error = server.acquire_lease(params).await.unwrap_err();
        assert!(error.contains("label"), "{error}");
    }

    #[tokio::test]
    async fn test_release_of_a_benchmark_reports_its_noise() {
        let (server, _) = server_with(MockDaemon::default());
        let mut params = acquire(ClassParam::CpuHeavy);
        params.0.kind = KindParam::BenchmarkExclusive;
        server.acquire_lease(params).await.unwrap();
        let released = json(
            server
                .release_lease(Parameters(ReleaseParams { lease_id: 1 }))
                .await,
        );
        assert_eq!(released["state"], "released");
        assert_eq!(released["noise"]["avg_cpu_pct"], 1.5);
        assert_eq!(released["noise"]["quiet_at_start"], true);
    }

    #[tokio::test]
    async fn test_acquire_with_bad_profile_is_a_tool_error() {
        let (server, daemon) = server_with(MockDaemon::default());
        let mut params = acquire(ClassParam::CpuHeavy);
        params.0.profile.cores = Some(4.0);
        let error = server.acquire_lease(params).await.unwrap_err();
        assert!(error.contains("not several"), "{error}");
        assert!(daemon.heartbeats().is_empty() && server.held.ids().is_empty());
    }

    #[tokio::test]
    async fn test_release_lease_stops_holding_it() {
        let (server, daemon) = server_with(MockDaemon::default());
        server
            .acquire_lease(acquire(ClassParam::CpuHeavy))
            .await
            .unwrap();
        let released = json(
            server
                .release_lease(Parameters(ReleaseParams { lease_id: 1 }))
                .await,
        );
        assert_eq!(released["state"], "released");
        assert!(released.get("noise").is_none());
        assert!(server.held.ids().is_empty());
        assert_eq!(daemon.releases(), [LeaseId(1)]);
        assert_eq!(released["run"]["used"]["cores"], 2.0);
        assert_eq!(released["run"]["counted"], true);
        assert_eq!(released["next"]["profile"]["ram_mb"], 1_100);
        assert!(
            released["next"]["reasons"][0]
                .as_str()
                .unwrap()
                .starts_with("cores 2.2 from p90")
        );

        let again = json(
            server
                .release_lease(Parameters(ReleaseParams { lease_id: 1 }))
                .await,
        );
        assert!(again.get("run").is_none() && again.get("next").is_none());
    }

    fn answer(lease_id: i64, answer: AnswerParam, cores: Option<f32>) -> Parameters<AnswerParams> {
        Parameters(AnswerParams {
            lease_id,
            answer,
            cores,
            ram_mb: None,
        })
    }

    #[tokio::test]
    async fn test_answer_resize_passes_ram_on_and_names_it_in_the_note() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));
        let with_ram = |kind, ram_mb| {
            let Parameters(params) = answer(1, kind, None);
            Parameters(AnswerParams {
                ram_mb: Some(ram_mb),
                ..params
            })
        };

        let more = json(
            server
                .answer_resize(with_ram(AnswerParam::More, 9_000))
                .await,
        );
        assert_eq!(
            (&more["cores"], &more["ram_mb"]),
            (&8.0.into(), &9_000.into())
        );
        assert_eq!(
            more["note"],
            "Lease 1 went from 4096 to 9000 MB of RAM. Allot does not resize it again in this \
             run."
        );
        let pinned = json(
            server
                .answer_resize(with_ram(AnswerParam::Pin, 9_000))
                .await,
        );
        assert_eq!(pinned["pin"]["ram_mb"], 9_000);
        let asked: Vec<_> = daemon
            .answers()
            .iter()
            .map(|(_, _, request)| (request.cores, request.ram_mb))
            .collect();
        assert_eq!(asked, [(None, Some(9_000)); 2]);
    }

    #[tokio::test]
    async fn test_answer_resize_asks_for_more_as_this_session_and_says_it_is_held() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));

        let more = json(
            server
                .answer_resize(answer(1, AnswerParam::More, Some(12.0)))
                .await,
        );

        assert_eq!(more["lease_id"], 1);
        assert_eq!(more["cores"], 12.0);
        assert_eq!(more["hold"], "held");
        assert_eq!(more["resize"]["cause"], "asked_more");
        assert!(more.get("pin").is_none());
        assert_eq!(
            more["note"],
            "Lease 1 went from 8.0 to 12.0 cores. Allot does not resize it again in this run."
        );
        let [(id, session, request)] = daemon.answers().try_into().unwrap();
        assert_eq!((id, session), (LeaseId(1), SessionKey("me".into())));
        assert_eq!(
            (request.answer, request.cores),
            (ResizeAnswer::More, Some(12.0))
        );
    }

    #[tokio::test]
    async fn test_answer_resize_keeps_the_size_and_holds_the_run() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));

        let kept = json(
            server
                .answer_resize(answer(1, AnswerParam::Keep, None))
                .await,
        );

        assert_eq!(kept["cores"], 8.0);
        assert!(kept.get("resize").is_none());
        assert_eq!(
            kept["note"],
            "Lease 1 keeps 8.0 cores and 4096 MB of RAM. Allot does not resize it again in this run."
        );
        assert_eq!(daemon.answers()[0].2.answer, ResizeAnswer::Keep);
    }

    #[tokio::test]
    async fn test_answer_resize_pins_the_job_and_names_the_pin() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));

        let pinned = json(
            server
                .answer_resize(answer(1, AnswerParam::Pin, Some(8.0)))
                .await,
        );

        assert_eq!(pinned["hold"], "pinned");
        assert_eq!(pinned["pin"]["job"], "cargo build|");
        assert_eq!(pinned["pin"]["cores"], 8.0);
        assert_eq!(
            pinned["note"],
            "Lease 1 keeps 8.0 cores and 4096 MB of RAM. Job `cargo build|` is pinned at 8.0 \
             cores and 4096 MB of RAM: its later runs reserve that and are never lowered."
        );
        assert_eq!(daemon.answers()[0].2.answer, ResizeAnswer::Pin);
    }

    #[tokio::test]
    async fn test_answer_resize_of_another_sessions_lease_is_a_tool_error() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(2, holder("them"), LeaseState::Active));
        let error = server
            .answer_resize(answer(2, AnswerParam::Keep, None))
            .await
            .unwrap_err();
        assert!(error.contains("another session"), "{error}");
    }

    #[tokio::test]
    async fn test_list_leases_defaults_to_this_session() {
        let (server, daemon) = server_with(MockDaemon::default());
        daemon.add_lease(lease(1, holder("me"), LeaseState::Active));
        daemon.add_lease(lease(2, holder("them"), LeaseState::Queued));
        daemon.add_lease(lease(3, holder("me"), LeaseState::Released));

        let mine = json(
            server
                .list_leases(Parameters(ListLeasesParams::default()))
                .await,
        );
        assert_eq!(mine["leases"].as_array().unwrap().len(), 1);
        assert_eq!(mine["leases"][0]["id"], 1);
        let everyone = ListLeasesParams { all_sessions: true };
        let all = json(server.list_leases(Parameters(everyone)).await);
        assert_eq!(all["leases"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_list_leases_marks_an_automatic_lease_by_its_call() {
        let (server, daemon) = server_with(MockDaemon::default());
        let mut automatic = lease(1, holder("me"), LeaseState::Active);
        automatic.automatic = Some(AutomaticCall::new("toolu_a"));
        daemon.add_lease(automatic);
        daemon.add_lease(lease(2, holder("me"), LeaseState::Active));

        let mine = json(
            server
                .list_leases(Parameters(ListLeasesParams::default()))
                .await,
        );

        assert_eq!(mine["leases"][0]["automatic"]["tool_use_id"], "toolu_a");
        assert!(mine["leases"][1].get("automatic").is_none(), "{mine}");
    }

    #[test]
    fn test_list_leases_description_names_the_automatic_field() {
        let tool = AllotServer::<MockDaemon>::tool_router()
            .list_all()
            .into_iter()
            .find(|tool| tool.name == "list_leases")
            .unwrap();
        let description = tool.description.unwrap();
        assert!(description.contains("automatic field"), "{description}");
    }

    #[tokio::test]
    async fn test_unreachable_daemon_is_a_readable_tool_error() {
        let (server, _) = server_with(MockDaemon::unreachable());
        let error = server.system_snapshot().await.unwrap_err();
        assert!(error.contains("not reachable"), "{error}");
    }

    #[tokio::test]
    async fn test_interrupted_acquire_says_how_to_find_or_resume_the_lease() {
        let (server, _) = server_with(MockDaemon::interrupted());
        let error = server
            .acquire_lease(acquire(ClassParam::CpuHeavy))
            .await
            .unwrap_err();
        assert!(error.contains("did not answer"), "{error}");
        assert!(error.contains("call list_leases"), "{error}");

        let resume = Parameters(AcquireParams {
            lease_id: Some(7),
            ..AcquireParams::default()
        });
        let error = server.acquire_lease(resume).await.unwrap_err();
        assert!(error.contains("only lease_id 7 again"), "{error}");
        assert!(server.held.ids().is_empty());
    }

    #[test]
    fn test_get_info_enables_tools_and_gives_instructions() {
        let (server, _) = server_with(MockDaemon::default());
        let info = server.get_info();
        assert!(info.capabilities.tools.is_some());
        assert!(info.instructions.unwrap().contains("acquire_lease"));
        assert_eq!(info.server_info.name, "allot-mcp");
    }

    #[test]
    fn test_instructions_name_automatic_leases_only_while_the_setting_is_on() {
        let off = AllotServer::new(
            Arc::new(MockDaemon::default()),
            holder("me"),
            Arc::default(),
            String::new(),
        );
        let text = off.get_info().instructions.unwrap();
        assert_eq!(text, INSTRUCTIONS);
        assert!(!text.contains("Automatic leases are on"), "{text}");
        let text = off
            .with_automatic_leases(true)
            .get_info()
            .instructions
            .unwrap();
        assert!(text.starts_with(INSTRUCTIONS), "{text}");
        // The names and rules the skill and the hook's block texts use.
        for needle in [
            "Automatic leases are on",
            "do not call acquire_lease for a heavy command the hook recognises",
            "benchmarks, a custom size, a preset or a pin",
            "acquire_lease and only that lease_id",
            "run the same command again",
            "Never call release_lease",
            "say it was cancelled",
        ] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
    }

    #[test]
    fn test_acquire_and_release_descriptions_tell_about_automatic_leases() {
        let tools = AllotServer::<MockDaemon>::tool_router().list_all();
        let description = |name: &str| {
            let tool = tools.iter().find(|tool| tool.name == name).unwrap();
            tool.description.as_deref().unwrap().to_owned()
        };
        let acquire = description("acquire_lease");
        assert!(acquire.contains("handed-over"), "{acquire}");
        assert!(acquire.contains("without release_lease"), "{acquire}");
        assert!(description("release_lease").contains("do not release it"));
    }

    #[test]
    fn test_tool_router_lists_the_six_tools() {
        let mut names: Vec<String> = AllotServer::<MockDaemon>::tool_router()
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "acquire_lease",
                "answer_resize",
                "can_fit",
                "list_leases",
                "release_lease",
                "system_snapshot"
            ]
        );
    }
}
