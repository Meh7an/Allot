//! Automatic leases: a lease the hook takes for one tool call, which allotd ends by itself.
//!
//! Such a lease gets no heartbeats and nobody releases it, so the daemon has to know when its
//! command is over. The hooks say so first. Processes alone never do: Claude Code gives the
//! shell of a light command, which has no lease, the same marks as the one a lease waits for, so
//! a command shell that is gone proves nothing about a call that may still sit at a permission
//! prompt. What processes decide is when a command that outlived its call is over.
//!
//! A shell is a *possible command* of a lease when it is a running child of the holder with a
//! [mark](crate::shell) that began no earlier than the call was let through, and, once the call is
//! in the background or its turn is over, no later than that allows. Where several are possible
//! the lease waits for all of them, so a doubt ends a lease late, never early.

use allot_shared::types::{
    AutomaticCall, BoundProcess, EndCause, Lease, LeaseBinding, LeaseId, LeaseState, SessionKey,
};

use crate::{
    ancestry::ProcessNode,
    binding::{predates, seconds_to_ms, started_before},
    process::ProcessTable,
    shell::CommandShell,
    work,
};

/// How long a lease waits for the end of a call nobody reports anything about, from the moment
/// the call was let through. A command approved at a permission prompt after this has no lease;
/// one that is running by then keeps it.
pub const WAIT_LIMIT_MS: i64 = 30 * 60_000;

/// How long after a call was reported as left running in the background its command may still
/// start: PostToolUse fires before the process exists.
pub const BACKGROUND_START_MS: i64 = 10_000;

/// Why the daemon ended an automatic lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallEnd {
    /// The call's command ran and is over.
    Ended,
    /// A hook reported that the call never started its command.
    NotStarted,
    /// The turn that made the call is over, and no command of it runs.
    TurnOver,
    /// Nothing was heard of the call for [`WAIT_LIMIT_MS`], and no command of it runs.
    WaitLimit,
}

impl CallEnd {
    /// The cause the lease ends with.
    pub fn cause(self) -> EndCause {
        match self {
            Self::Ended | Self::NotStarted | Self::TurnOver => EndCause::Released,
            Self::WaitLimit => EndCause::Expired,
        }
    }

    /// The words for the audit trail.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Ended => "its command ended",
            Self::NotStarted => "its command never started",
            Self::TurnOver => "the turn that ran its command is over",
            Self::WaitLimit => "no command seen within 30 minutes of its tool call",
        }
    }

    /// Whether a command ran to its end under the lease, so its run belongs in the history. A
    /// turn the user interrupted may have cut its command short, which would teach too little.
    pub fn is_whole_run(self) -> bool {
        self == Self::Ended
    }
}

/// What one look at the process table changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallChanges {
    /// The leases to end, and why.
    pub over: Vec<(LeaseId, CallEnd)>,
    /// The leases whose command's root process changed, with the new one.
    pub roots: Vec<(LeaseId, Option<BoundProcess>)>,
}

/// Where a lease's call stands, as the hooks reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The hook stopped waiting for the lease and blocked its call, so the lease is for
    /// whichever call comes to [claim](Calls::claim) it.
    Unclaimed,
    /// Its command may wait for a permission, or run.
    Open,
    /// The call returned and left its command running.
    Background { since_ms: i64 },
    /// No command starts any more; one that began by `latest_start_ms` may still run.
    Over {
        since_ms: i64,
        latest_start_ms: i64,
        why: CallEnd,
    },
}

#[derive(Debug, Clone)]
struct Call {
    lease: LeaseId,
    phase: Phase,
    /// How many possible commands the latest sample showed running.
    running: usize,
    /// The first possible command seen in this phase of the call.
    first: Option<BoundProcess>,
    /// Whether another one was seen too, so none is known to be the lease's.
    several: bool,
}

impl Call {
    fn new(lease: LeaseId, phase: Phase) -> Self {
        Self {
            lease,
            phase,
            running: 0,
            first: None,
            several: false,
        }
    }

    fn end_turn(&mut self, why: CallEnd, now_ms: i64) {
        let latest_start_ms = match self.phase {
            Phase::Unclaimed | Phase::Open => now_ms,
            Phase::Background { since_ms } => since_ms.saturating_add(BACKGROUND_START_MS),
            Phase::Over { .. } => return,
        };
        self.phase = Phase::Over {
            since_ms: now_ms,
            latest_start_ms,
            why,
        };
    }

    /// The possible commands of `lease` that run in `table`.
    fn possible(&self, lease: &Lease, table: &ProcessTable) -> Vec<BoundProcess> {
        let Some(report) = report_of(lease) else {
            return Vec::new();
        };
        let holder = &lease.holder;
        if !table.is_running(holder.pid, holder.pid_start_time) {
            return Vec::new();
        }
        let latest_start_ms = match self.phase {
            Phase::Unclaimed | Phase::Open => i64::MAX,
            Phase::Background { since_ms } => since_ms.saturating_add(BACKGROUND_START_MS),
            Phase::Over {
                latest_start_ms, ..
            } => latest_start_ms,
        };
        table
            .children(holder.pid)
            .filter(|node| began_after(table, node, report.bound_at_ms))
            .filter(|node| seconds_to_ms(node.start_time) <= latest_start_ms)
            .map(|node| BoundProcess {
                pid: node.pid,
                start_time: node.start_time,
            })
            .collect()
    }

    /// Takes the possible commands one sample showed.
    fn note(&mut self, running: &[BoundProcess]) {
        self.running = running.len();
        for &process in running {
            let first = *self.first.get_or_insert(process);
            self.several |= first != process;
        }
    }

    /// Why the lease ends now that `table` was looked at; `None` while a possible command runs
    /// or may still start.
    fn end(&self, table: &ProcessTable, now_ms: i64) -> Option<CallEnd> {
        if self.running > 0 {
            return None;
        }
        match self.phase {
            Phase::Unclaimed | Phase::Open => None,
            Phase::Background { since_ms } => {
                let settled_ms = since_ms.saturating_add(BACKGROUND_START_MS);
                let settled = now_ms >= settled_ms && table.covers(settled_ms);
                (settled && self.first.is_some()).then_some(CallEnd::Ended)
            }
            Phase::Over { since_ms, why, .. } => table.covers(since_ms).then_some(why),
        }
    }
}

/// Whether `node` is a command shell whose command began no earlier than `at_ms`.
fn began_after(table: &ProcessTable, node: &ProcessNode, at_ms: i64) -> bool {
    match table.shell_of(node.pid) {
        Some(CommandShell::Fresh) => !started_before(node, at_ms),
        // It may have started long before the call; what it runs may not.
        Some(CommandShell::Waiting) => {
            work::started_at(table, node).is_some_and(|work_start| !predates(work_start, at_ms))
        }
        None => false,
    }
}

/// The report of the call the automatic `lease` is for; `None` until it is granted, and while no
/// call has claimed it.
fn report_of(lease: &Lease) -> Option<&LeaseBinding> {
    lease.bindings.first()
}

/// The calls of every tracked automatic lease.
#[derive(Debug, Clone, Default)]
pub(crate) struct Calls {
    calls: Vec<Call>,
}

impl Calls {
    /// Follows `lease`, just requested by a hook that waits for it. Other leases are ignored.
    pub(crate) fn track(&mut self, lease: &Lease) {
        if lease.automatic.is_some() {
            self.calls.push(Call::new(lease.id, Phase::Open));
        }
    }

    /// Follows `lease` again after a restart at `now_ms`. The hook that waited for a queued one
    /// is gone, and of an active one only what the lease stores is left.
    pub(crate) fn restore(&mut self, lease: &Lease, now_ms: i64) {
        let Some(automatic) = &lease.automatic else {
            return;
        };
        let call = match report_of(lease) {
            None => Call::new(lease.id, Phase::Unclaimed),
            Some(_) if automatic.background_task_id.is_none() => Call::new(lease.id, Phase::Open),
            Some(report) => Call {
                first: report.root,
                ..Call::new(lease.id, Phase::Background { since_ms: now_ms })
            },
        };
        self.calls.push(call);
    }

    /// Forgets the calls of leases no longer in `leases`.
    pub(crate) fn retain(&mut self, leases: &[Lease]) {
        self.calls
            .retain(|call| leases.iter().any(|lease| lease.id == call.lease));
    }

    /// Takes the call of `id` as blocked, so the lease waits for another to claim it.
    pub(crate) fn hand_over(&mut self, id: LeaseId) {
        if let Some(call) = self.get_mut(id) {
            *call = Call::new(id, Phase::Unclaimed);
        }
    }

    /// Whether the call of `id` was blocked and no other has claimed the lease yet.
    pub(crate) fn is_unclaimed(&self, id: LeaseId) -> bool {
        self.get(id)
            .is_some_and(|call| call.phase == Phase::Unclaimed)
    }

    /// Takes a call that was just let through as the one `id` is for.
    pub(crate) fn claim(&mut self, id: LeaseId) {
        if let Some(call) = self.get_mut(id) {
            *call = Call::new(id, Phase::Open);
        }
    }

    /// The active lease of `session` that is for the call `tool_use_id`.
    pub(crate) fn lease_of(
        &self,
        leases: &[Lease],
        session: &SessionKey,
        tool_use_id: &str,
    ) -> Option<LeaseId> {
        of_session(leases, session)
            .filter(|(_, automatic)| automatic.tool_use_id == tool_use_id)
            .map(|(lease, _)| lease.id)
            .find(|&id| !self.is_unclaimed(id))
    }

    /// Takes the report that the call of `id` left its command running. Shells seen before it
    /// and gone by now cannot be that command, so the search starts over.
    pub(crate) fn left_running(&mut self, id: LeaseId, now_ms: i64) {
        if let Some(call) = self.get_mut(id)
            && !matches!(call.phase, Phase::Background { .. })
        {
            *call = Call::new(id, Phase::Background { since_ms: now_ms });
        }
    }

    /// Takes the report that the call of `id` never started its command, and returns whether the
    /// lease ends at once. While a possible command runs the lease waits for it: the report that
    /// the call left its command running may have been lost.
    pub(crate) fn never_started(&mut self, id: LeaseId, now_ms: i64) -> bool {
        match self.get_mut(id) {
            Some(call) if matches!(call.phase, Phase::Background { .. }) => false,
            Some(call) if call.running > 0 => {
                call.end_turn(CallEnd::NotStarted, now_ms);
                false
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Takes the report that the user interrupted the turn of `session`. It names no agent, and
    /// a background subagent goes on, so a subagent's call is only over when its command seems
    /// to run: the interruption then stops it, or the lease waits for it.
    pub(crate) fn interrupted(&mut self, leases: &[Lease], session: &SessionKey, now_ms: i64) {
        for (lease, automatic) in of_session(leases, session) {
            let Some(call) = self.get_mut(lease.id) else {
                continue;
            };
            let left_running = matches!(call.phase, Phase::Background { .. });
            if !left_running && (automatic.agent_id.is_none() || call.running > 0) {
                call.end_turn(CallEnd::TurnOver, now_ms);
            }
        }
    }

    /// Takes the report that a turn of `session`, or of its subagent `agent_id`, ended with the
    /// background tasks `tasks` still running. Every other call of that turn is over.
    pub(crate) fn turn_ended(
        &mut self,
        leases: &[Lease],
        session: &SessionKey,
        agent_id: Option<&str>,
        tasks: &[String],
        now_ms: i64,
    ) {
        let of_turn = of_session(leases, session)
            .filter(|(_, automatic)| automatic.agent_id.as_deref() == agent_id);
        for (lease, automatic) in of_turn {
            let runs = automatic
                .background_task_id
                .as_ref()
                .is_some_and(|task| tasks.contains(task));
            if !runs && let Some(call) = self.get_mut(lease.id) {
                call.end_turn(CallEnd::TurnOver, now_ms);
            }
        }
    }

    /// Looks for the possible commands of each active lease in `table` at `now_ms`.
    ///
    /// The root of a lease's command is the only possible command that runs, unless it is
    /// another automatic lease's as well: a kill must not guess. A root that exited is kept, as
    /// for other leases.
    pub(crate) fn observe(
        &mut self,
        leases: &[Lease],
        table: &ProcessTable,
        now_ms: i64,
    ) -> CallChanges {
        let mut changes = CallChanges::default();
        let mut sighted: Vec<(&Lease, Vec<BoundProcess>)> = Vec::new();
        for (lease, _) in active(leases) {
            let Some(call) = self.get_mut(lease.id) else {
                continue;
            };
            let let_through_ms = report_of(lease)
                .map(|report| report.bound_at_ms)
                .or(lease.granted_at_ms)
                .unwrap_or(now_ms);
            let silent = matches!(call.phase, Phase::Open | Phase::Unclaimed);
            if silent && now_ms >= let_through_ms.saturating_add(WAIT_LIMIT_MS) {
                call.end_turn(CallEnd::WaitLimit, now_ms);
            }
            let running = call.possible(lease, table);
            call.note(&running);
            if let Some(end) = call.end(table, now_ms) {
                changes.over.push((lease.id, end));
            }
            sighted.push((lease, running));
        }
        for (lease, running) in &sighted {
            let Some(report) = report_of(lease).filter(|_| !running.is_empty()) else {
                continue;
            };
            let root = match running.as_slice() {
                [only] => sighted
                    .iter()
                    .all(|(other, seen)| other.id == lease.id || !seen.contains(only))
                    .then_some(*only),
                _ => None,
            };
            if root != report.root {
                changes.roots.push((lease.id, root));
            }
        }
        changes
    }

    /// Whether lease `id` keeps its reservation however idle its session is: its call may wait
    /// at a permission prompt, or the one command it left running runs.
    pub(crate) fn holds_while_idle(&self, id: LeaseId) -> bool {
        self.get(id).is_some_and(|call| match call.phase {
            Phase::Open => true,
            Phase::Background { .. } => call.running == 1 && !call.several,
            Phase::Unclaimed | Phase::Over { .. } => false,
        })
    }

    /// When the first possible command of lease `id` started, in milliseconds since the Unix
    /// epoch; `None` when none was seen.
    pub(crate) fn command_start_ms(&self, id: LeaseId) -> Option<i64> {
        let first = self.get(id)?.first?;
        Some(seconds_to_ms(first.start_time))
    }

    fn get(&self, id: LeaseId) -> Option<&Call> {
        self.calls.iter().find(|call| call.lease == id)
    }

    fn get_mut(&mut self, id: LeaseId) -> Option<&mut Call> {
        self.calls.iter_mut().find(|call| call.lease == id)
    }
}

/// The active automatic leases of `leases`, with their calls.
fn active(leases: &[Lease]) -> impl Iterator<Item = (&Lease, &AutomaticCall)> {
    leases
        .iter()
        .filter(|lease| lease.state == LeaseState::Active)
        .filter_map(|lease| Some((lease, lease.automatic.as_ref()?)))
}

fn of_session<'a>(
    leases: &'a [Lease],
    session: &SessionKey,
) -> impl Iterator<Item = (&'a Lease, &'a AutomaticCall)> {
    active(leases).filter(move |(lease, _)| lease.holder.session == *session)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use allot_shared::types::{LeaseKind, Snapshot};

    use super::*;
    use crate::{
        idle::{IdleWatch, quick_overruns},
        ledger::{Ledger, LedgerError, LedgerSettings},
        sampler::RawProcess,
        test_support::{
            active_lease, holder, profile, queued_lease, raw_process, session_usage, snapshot,
        },
        work::WorkWatch,
    };

    const SESSION: &str = "s";
    /// When every lease below is granted, in seconds.
    const GRANT: i64 = 1_000;
    /// An agent's ID, for a call of a subagent.
    const AGENT: &str = "agent_1";

    /// A ledger beside the processes of one machine, sampled on demand.
    struct Machine {
        ledger: Ledger,
        processes: Vec<RawProcess>,
        work: WorkWatch,
        /// Seconds since the Unix epoch.
        now: i64,
    }

    impl Machine {
        fn new() -> Self {
            let session = holder(SESSION);
            Self {
                ledger: Ledger::new(LedgerSettings::from_config(
                    &allot_shared::config::Config::default(),
                )),
                processes: vec![raw_process(
                    session.pid,
                    None,
                    "claude.exe",
                    session.pid_start_time,
                )],
                work: WorkWatch::default(),
                now: GRANT,
            }
        }

        fn now_ms(&self) -> i64 {
            self.now * 1_000
        }

        fn snapshot(&self) -> Snapshot {
            Snapshot {
                taken_at_ms: self.now_ms(),
                sessions: vec![session_usage(SESSION, 0.02)],
                ..snapshot(0.0, 0, None)
            }
        }

        fn table(&mut self) -> ProcessTable {
            let mut table = ProcessTable::at(&self.processes, self.now_ms());
            self.work.observe(&mut table, &[holder(SESSION)]);
            table
        }

        /// Requests the automatic lease `id` for the call `toolu_<id>` of `agent`.
        fn request(&mut self, id: i64, agent: Option<&str>) -> LeaseId {
            let now_ms = self.now_ms();
            let lease = Lease {
                automatic: Some(AutomaticCall {
                    agent_id: agent.map(str::to_owned),
                    ..AutomaticCall::new(tool(id))
                }),
                min_cores: Some(1.0),
                ..queued_lease(id, SESSION, profile(1.0, 100), LeaseKind::Normal, now_ms)
            };
            self.ledger.enqueue(lease).unwrap();
            LeaseId(id)
        }

        fn tick(&mut self) {
            let (now_ms, snapshot) = (self.now_ms(), self.snapshot());
            let table = self.table();
            self.ledger.tick(now_ms, &snapshot, &table);
        }

        /// [`Machine::request`], granted at once.
        fn grant(&mut self, id: i64, agent: Option<&str>) -> LeaseId {
            let id = self.request(id, agent);
            self.tick();
            assert_eq!(self.lease(id).state, LeaseState::Active);
            id
        }

        fn lease(&self, id: LeaseId) -> &Lease {
            let mut leases = self.ledger.leases().iter();
            leases.find(|lease| lease.id == id).expect("tracked")
        }

        fn root(&self, id: LeaseId) -> Option<u32> {
            self.lease(id).bindings[0].root.map(|root| root.pid)
        }

        /// Starts a process of the session now.
        fn start(&mut self, pid: u32, name: &str, shell: Option<CommandShell>) {
            let start_time = u64::try_from(self.now).unwrap();
            self.processes.push(RawProcess {
                shell,
                ..raw_process(pid, Some(holder(SESSION).pid), name, start_time)
            });
        }

        fn start_command(&mut self, pid: u32) {
            self.start(pid, "bash.exe", Some(CommandShell::Fresh));
        }

        fn exit(&mut self, pid: u32) {
            self.processes.retain(|process| process.pid != pid);
        }

        /// Samples once a second for `seconds`, ends the leases that are over as the daemon
        /// does, and returns them with the second they ended.
        fn run(&mut self, seconds: i64) -> Vec<(LeaseId, CallEnd, i64)> {
            let mut ended = Vec::new();
            for _ in 0..seconds {
                self.now += 1;
                self.tick();
                let now_ms = self.now_ms();
                let table = self.table();
                for (id, why) in self.ledger.observe_calls(&table, now_ms).over {
                    self.ledger.end(id, why.cause(), now_ms).unwrap();
                    ended.push((id, why, self.now));
                }
            }
            ended
        }

        fn left_running(&mut self, id: LeaseId, task: &str) {
            let now_ms = self.now_ms();
            let session = holder(SESSION).session;
            let left = self
                .ledger
                .call_left_running(&session, &tool(id.0), task, now_ms);
            assert_eq!(left.map(|lease| lease.id), Some(id));
        }

        fn interrupt(&mut self) {
            let now_ms = self.now_ms();
            self.ledger.interrupted(&holder(SESSION).session, now_ms);
        }

        fn stop(&mut self, agent: Option<&str>, tasks: &[&str]) {
            let now_ms = self.now_ms();
            let tasks: Vec<String> = tasks.iter().map(|&task| task.to_owned()).collect();
            let session = holder(SESSION).session;
            self.ledger.turn_ended(&session, agent, &tasks, now_ms);
        }

        fn restart(&mut self) {
            let leases = self.ledger.leases().to_vec();
            self.ledger = Machine::new().ledger;
            self.work = WorkWatch::default();
            for lease in leases {
                self.ledger.restore(lease, self.now * 1_000).unwrap();
            }
        }
    }

    fn tool(id: i64) -> String {
        format!("toolu_{id}")
    }

    fn ids(ended: &[(LeaseId, CallEnd, i64)]) -> Vec<(LeaseId, CallEnd)> {
        ended.iter().map(|&(id, why, _)| (id, why)).collect()
    }

    #[test]
    fn test_grant_ties_the_lease_to_its_call_and_needs_no_heartbeat() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        let report = &machine.lease(id).bindings;
        assert_eq!(report, &[LeaseBinding::of_call(tool(1), GRANT * 1_000)]);
        // Ten heartbeat deadlines pass.
        assert!(machine.run(600).is_empty());
        assert_eq!(machine.lease(id).state, LeaseState::Active);
    }

    #[test]
    fn test_queued_lease_still_expires_without_a_heartbeat() {
        let mut machine = Machine::new();
        let id = machine.request(1, None);
        let big = profile(1_000.0, 100);
        // Never fits, so it stays queued.
        machine.ledger.end(id, EndCause::Removed, 0).unwrap();
        let lease = Lease {
            automatic: Some(AutomaticCall::new(tool(2))),
            ..queued_lease(2, SESSION, big, LeaseKind::Normal, machine.now_ms())
        };
        machine.ledger.enqueue(lease).unwrap();
        machine.run(59);
        assert_eq!(machine.ledger.leases().len(), 1);
        machine.run(1);
        assert!(machine.ledger.leases().is_empty());
    }

    #[test]
    fn test_lease_covers_its_own_call_only() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        let session = holder(SESSION).session;
        let before = machine.lease(id).clone();
        let mut bind = |binding| machine.ledger.bind(id, &session, binding).cloned();
        assert_eq!(bind(LeaseBinding::of_call(tool(1), 9_999_000)), Ok(before));
        let other = LeaseBinding::of_call(tool(2), 9_999_000);
        assert_eq!(bind(other), Err(LedgerError::OtherCall(id)));
        let process = BoundProcess {
            pid: 70,
            start_time: 1_000,
        };
        let guard = LeaseBinding::guard(process, 9_999_000);
        assert_eq!(bind(guard), Err(LedgerError::OtherCall(id)));
    }

    #[test]
    fn test_foreground_command_is_found_and_ends_by_its_report_only() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.run(2);
        machine.start_command(20);
        machine.run(1);
        assert_eq!(machine.root(id), Some(20));
        machine.exit(20);
        // PostToolUse may be late; the process alone ends nothing.
        assert!(machine.run(60).is_empty());
        assert_eq!(machine.root(id), Some(20));
        let session = holder(SESSION).session;
        assert_eq!(machine.ledger.lease_of_call(&session, &tool(1)), Some(id));
        assert_eq!(
            machine.ledger.command_start_ms(id),
            Some((GRANT + 2) * 1_000)
        );
        let elsewhere = holder("other").session;
        assert_eq!(machine.ledger.lease_of_call(&elsewhere, &tool(1)), None);
    }

    #[test]
    fn test_hooks_and_light_commands_before_the_grant_are_never_the_command() {
        let mut machine = Machine::new();
        machine.start_command(19);
        machine.run(5);
        let id = machine.grant(1, None);
        machine.start(20, "python.exe", None);
        machine.start(21, "bash.exe", None);
        machine.run(3);
        assert_eq!(machine.root(id), None);
        assert_eq!(machine.ledger.command_start_ms(id), None);
    }

    #[test]
    fn test_waiting_shell_counts_once_it_works_for_the_call() {
        let mut machine = Machine::new();
        // Started while the model still wrote the call.
        machine.start(20, "bash.exe", Some(CommandShell::Waiting));
        machine.run(5);
        let id = machine.grant(1, None);
        machine.run(2);
        assert_eq!(machine.root(id), None);
        let start_time = u64::try_from(machine.now).unwrap();
        machine
            .processes
            .push(raw_process(21, Some(20), "cargo.exe", start_time));
        machine.run(1);
        assert_eq!(machine.root(id), Some(20));
    }

    #[test]
    fn test_waiting_shell_that_worked_before_the_call_is_another_commands() {
        let mut machine = Machine::new();
        machine.start(20, "bash.exe", Some(CommandShell::Waiting));
        let start_time = u64::try_from(machine.now).unwrap();
        machine
            .processes
            .push(raw_process(21, Some(20), "npm.exe", start_time));
        machine.run(5);
        let id = machine.grant(1, None);
        machine.run(3);
        assert_eq!(machine.root(id), None);
    }

    #[test]
    fn test_command_approved_after_twenty_minutes_is_still_found() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        assert!(machine.run(1_200).is_empty());
        machine.start_command(20);
        machine.run(1);
        assert_eq!(machine.root(id), Some(20));
        // It runs past the limit and keeps the lease until it ends.
        assert!(machine.run(900).is_empty());
        machine.exit(20);
        let ended = machine.run(5);
        assert_eq!(ids(&ended), [(id, CallEnd::WaitLimit)]);
    }

    #[test]
    fn test_light_commands_at_an_open_prompt_never_end_the_lease() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        for pid in 20..60 {
            machine.start_command(pid);
            assert!(machine.run(2).is_empty());
            machine.exit(pid);
            assert!(machine.run(2).is_empty());
        }
        assert_eq!(machine.lease(id).state, LeaseState::Active);
        assert_eq!(machine.ledger.held_while_idle(), [id]);
    }

    #[test]
    fn test_lease_ends_at_the_wait_limit_when_nothing_is_heard() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        let limit = WAIT_LIMIT_MS / 1_000;
        assert!(machine.run(limit - 1).is_empty());
        let ended = machine.run(5);
        assert_eq!(ids(&ended), [(id, CallEnd::WaitLimit)]);
        assert_eq!(CallEnd::WaitLimit.cause(), EndCause::Expired);
        assert!(!CallEnd::WaitLimit.is_whole_run());
    }

    #[test]
    fn test_background_command_keeps_the_lease_until_its_process_ends() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.run(1);
        machine.left_running(id, "bash_1");
        // PostToolUse came before the process existed.
        machine.run(1);
        machine.start_command(20);
        assert!(machine.run(600).is_empty());
        assert_eq!(machine.root(id), Some(20));
        assert_eq!(machine.ledger.held_while_idle(), [id]);
        machine.exit(20);
        let ended = machine.run(3);
        assert_eq!(ids(&ended), [(id, CallEnd::Ended)]);
        assert_eq!(
            ended[0].2,
            machine.now - 2,
            "on the first sample without it"
        );
    }

    #[test]
    fn test_command_moved_to_the_background_is_the_one_that_ran_before() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        // A light command of a subagent comes and goes while the command waits at a prompt.
        machine.start_command(19);
        machine.run(1);
        machine.exit(19);
        machine.start_command(20);
        machine.run(120);
        machine.left_running(id, "bash_1");
        assert!(machine.run(60).is_empty());
        assert_eq!(machine.ledger.held_while_idle(), [id], "only one is left");
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(id, CallEnd::Ended)]);
    }

    #[test]
    fn test_background_command_too_quick_to_see_waits_for_its_turn_to_end() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.left_running(id, "bash_1");
        assert!(machine.run(60).is_empty());
        assert!(machine.ledger.held_while_idle().is_empty(), "it idles out");
        machine.stop(None, &["bash_1"]);
        assert!(machine.run(60).is_empty());
        machine.stop(None, &[]);
        assert_eq!(ids(&machine.run(3)), [(id, CallEnd::TurnOver)]);
    }

    #[test]
    fn test_light_command_after_the_background_window_is_not_taken_for_it() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.left_running(id, "bash_1");
        machine.start_command(20);
        machine.run(30);
        machine.start_command(21);
        machine.run(1);
        assert_eq!(machine.root(id), Some(20));
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(id, CallEnd::Ended)]);
    }

    #[test]
    fn test_two_background_commands_at_once_are_held_until_both_end() {
        let mut machine = Machine::new();
        let first = machine.grant(1, None);
        let second = machine.grant(2, Some(AGENT));
        machine.left_running(first, "bash_1");
        machine.left_running(second, "bash_2");
        machine.start_command(20);
        machine.start_command(21);
        machine.run(30);
        // Neither is given a process a kill could hit.
        assert_eq!((machine.root(first), machine.root(second)), (None, None));
        machine.exit(20);
        assert!(machine.run(60).is_empty());
        // One of them is over, but which is unknown, so an idle session frees both.
        assert!(machine.ledger.held_while_idle().is_empty());
        machine.exit(21);
        let mut ended = ids(&machine.run(1));
        ended.sort_by_key(|(id, _)| *id);
        assert_eq!(ended, [(first, CallEnd::Ended), (second, CallEnd::Ended)]);
    }

    #[test]
    fn test_two_background_commands_apart_each_end_with_their_own_process() {
        let mut machine = Machine::new();
        let first = machine.grant(1, None);
        machine.left_running(first, "bash_1");
        machine.start_command(20);
        machine.run(15);
        let second = machine.grant(2, None);
        machine.left_running(second, "bash_2");
        machine.start_command(21);
        machine.run(15);
        assert_eq!(
            (machine.root(first), machine.root(second)),
            (Some(20), Some(21))
        );
        machine.exit(21);
        assert_eq!(ids(&machine.run(1)), [(second, CallEnd::Ended)]);
        assert!(machine.run(60).is_empty());
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(first, CallEnd::Ended)]);
    }

    #[test]
    fn test_report_that_a_call_never_started_ends_only_its_lease() {
        let mut machine = Machine::new();
        let first = machine.grant(1, None);
        let second = machine.grant(2, None);
        machine.run(30);
        let session = holder(SESSION).session;
        let now_ms = machine.now_ms();
        let mut report = |id| machine.ledger.call_not_started(&session, &tool(id), now_ms);
        assert_eq!(report(1), Some(first));
        assert_eq!(report(9), None);
        assert_eq!(machine.lease(second).state, LeaseState::Active);
        assert!(!CallEnd::NotStarted.is_whole_run());
    }

    #[test]
    fn test_report_that_a_call_never_started_waits_for_a_command_that_may_be_its() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        let session = holder(SESSION).session;
        machine.start_command(20);
        machine.run(5);
        let now_ms = machine.now_ms();
        let ended = machine.ledger.call_not_started(&session, &tool(1), now_ms);
        assert_eq!(ended, None);
        assert!(machine.run(30).is_empty());
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(id, CallEnd::NotStarted)]);

        let background = machine.grant(2, None);
        machine.left_running(background, "bash_2");
        let now_ms = machine.now_ms();
        let ended = machine.ledger.call_not_started(&session, &tool(2), now_ms);
        assert_eq!(ended, None, "PostToolBatch names it too");
        assert!(machine.run(30).is_empty());
    }

    #[test]
    fn test_interrupt_ends_a_call_at_its_prompt() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.run(30);
        machine.interrupt();
        let ended = machine.run(5);
        assert_eq!(ids(&ended), [(id, CallEnd::TurnOver)]);
    }

    #[test]
    fn test_interrupt_waits_for_a_command_left_behind() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.start_command(20);
        machine.run(30);
        machine.interrupt();
        // The next turn's commands are not the interrupted call's.
        machine.run(3);
        machine.start_command(21);
        assert!(machine.run(60).is_empty());
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(id, CallEnd::TurnOver)]);
    }

    #[test]
    fn test_interrupt_leaves_background_commands_and_waiting_subagents_alone() {
        let mut machine = Machine::new();
        let background = machine.grant(1, None);
        machine.left_running(background, "bash_1");
        machine.start_command(20);
        machine.run(30);
        // A background subagent waits at its own permission prompt, and so does the main turn.
        let waiting = machine.grant(2, Some(AGENT));
        let main = machine.grant(3, None);
        machine.run(5);
        machine.interrupt();
        assert_eq!(ids(&machine.run(60)), [(main, CallEnd::TurnOver)]);
        assert_eq!(machine.ledger.held_while_idle(), [background, waiting]);
    }

    #[test]
    fn test_interrupt_ends_a_subagents_command_it_stopped() {
        let mut machine = Machine::new();
        let id = machine.grant(1, Some(AGENT));
        machine.start_command(20);
        machine.run(30);
        machine.interrupt();
        machine.exit(20);
        assert_eq!(ids(&machine.run(3)), [(id, CallEnd::TurnOver)]);
    }

    #[test]
    fn test_stop_ends_the_calls_of_its_own_agent_only() {
        let mut machine = Machine::new();
        let main = machine.grant(1, None);
        let agent = machine.grant(2, Some(AGENT));
        let other = machine.grant(3, Some("agent_2"));
        machine.run(5);
        machine.stop(None, &[]);
        assert_eq!(ids(&machine.run(5)), [(main, CallEnd::TurnOver)]);
        machine.stop(Some(AGENT), &[]);
        assert_eq!(ids(&machine.run(5)), [(agent, CallEnd::TurnOver)]);
        assert_eq!(machine.lease(other).state, LeaseState::Active);
    }

    #[test]
    fn test_stop_keeps_a_lease_whose_task_still_runs() {
        let mut machine = Machine::new();
        let id = machine.grant(1, Some(AGENT));
        machine.left_running(id, "bash_1");
        machine.start_command(20);
        machine.run(30);
        // The subagent that started it stops, then the main turn does.
        machine.stop(Some(AGENT), &["bash_1"]);
        machine.stop(None, &[]);
        assert!(machine.run(300).is_empty());
        machine.exit(20);
        assert_eq!(ids(&machine.run(1)), [(id, CallEnd::Ended)]);
    }

    #[test]
    fn test_two_open_prompts_end_each_on_its_own_report() {
        let mut machine = Machine::new();
        let first = machine.grant(1, Some(AGENT));
        let second = machine.grant(2, Some("agent_2"));
        machine.run(400);
        // The first is approved and runs to its end; the second still waits.
        machine.start_command(20);
        machine.run(10);
        machine.exit(20);
        machine.run(5);
        let session = holder(SESSION).session;
        assert_eq!(
            machine.ledger.lease_of_call(&session, &tool(1)),
            Some(first)
        );
        let now_ms = machine.now_ms();
        machine
            .ledger
            .end(first, EndCause::Released, now_ms)
            .unwrap();
        assert!(machine.run(400).is_empty());
        assert_eq!(machine.lease(second).state, LeaseState::Active);
        assert_eq!(machine.ledger.held_while_idle(), [second]);
    }

    #[test]
    fn test_a_command_two_leases_could_run_is_bound_to_neither() {
        let mut machine = Machine::new();
        let first = machine.grant(1, None);
        let second = machine.grant(2, Some(AGENT));
        machine.start_command(20);
        machine.run(1);
        assert_eq!((machine.root(first), machine.root(second)), (None, None));
        let now_ms = machine.now_ms();
        machine
            .ledger
            .end(second, EndCause::Released, now_ms)
            .unwrap();
        machine.run(1);
        assert_eq!(machine.root(first), Some(20));
    }

    #[test]
    fn test_handed_over_lease_waits_for_the_call_that_claims_it() {
        let mut machine = Machine::new();
        let id = machine.request(1, Some(AGENT));
        assert!(machine.ledger.hand_over(id));
        machine.tick();
        assert_eq!(machine.lease(id).state, LeaseState::Active);
        assert!(machine.lease(id).bindings.is_empty());
        assert!(!machine.ledger.hand_over(id), "granted already");
        // PostToolBatch names the blocked call, which is not the lease's any more.
        let session = holder(SESSION).session;
        assert_eq!(machine.ledger.call_not_started(&session, &tool(1), 0), None);
        assert!(machine.ledger.held_while_idle().is_empty());

        machine.run(5);
        let rerun = LeaseBinding::of_call("toolu_rerun", machine.now_ms());
        machine.ledger.bind(id, &session, rerun.clone()).unwrap();
        let lease = machine.lease(id);
        assert_eq!(lease.bindings, [rerun]);
        let call = lease.automatic.clone().unwrap();
        assert_eq!(call.tool_use_id, "toolu_rerun");
        assert_eq!(call.agent_id.as_deref(), Some(AGENT));
        assert_eq!(
            machine.ledger.lease_of_call(&session, "toolu_rerun"),
            Some(id)
        );
        assert_eq!(machine.ledger.held_while_idle(), [id]);
        let another = LeaseBinding::of_call("toolu_another", machine.now_ms());
        assert_eq!(
            machine.ledger.bind(id, &session, another),
            Err(LedgerError::OtherCall(id))
        );
    }

    #[test]
    fn test_handed_over_lease_nobody_claims_ends_at_the_limit() {
        let mut machine = Machine::new();
        let id = machine.request(1, None);
        machine.ledger.hand_over(id);
        machine.tick();
        let ended = machine.run(WAIT_LIMIT_MS / 1_000 + 5);
        assert_eq!(ids(&ended), [(id, CallEnd::WaitLimit)]);
    }

    #[test]
    fn test_restart_keeps_an_open_call_open() {
        let mut machine = Machine::new();
        let id = machine.grant(1, None);
        machine.run(30);
        machine.restart();
        assert!(machine.run(600).is_empty());
        machine.start_command(20);
        machine.run(1);
        assert_eq!(machine.root(id), Some(20));
        let session = holder(SESSION).session;
        assert_eq!(machine.ledger.lease_of_call(&session, &tool(1)), Some(id));
    }

    #[test]
    fn test_restart_keeps_a_background_command_and_sees_one_that_ended_meanwhile() {
        let mut machine = Machine::new();
        let runs = machine.grant(1, None);
        machine.left_running(runs, "bash_1");
        machine.start_command(20);
        machine.run(30);
        machine.restart();
        assert!(machine.run(300).is_empty());
        assert_eq!(machine.root(runs), Some(20));
        // It ends while allotd is down.
        machine.exit(20);
        machine.restart();
        let ended = machine.run(20);
        assert_eq!(ids(&ended), [(runs, CallEnd::Ended)]);
    }

    #[test]
    fn test_restart_leaves_a_queued_lease_to_the_next_call() {
        let mut machine = Machine::new();
        let id = machine.request(1, None);
        machine.restart();
        machine.tick();
        assert!(machine.lease(id).bindings.is_empty());
        let session = holder(SESSION).session;
        let rerun = LeaseBinding::of_call("toolu_rerun", machine.now_ms());
        assert!(machine.ledger.bind(id, &session, rerun).is_ok());
    }

    #[test]
    fn test_idle_release_skips_a_lease_that_waits_at_a_prompt() {
        let after = Duration::from_secs(180);
        let mut machine = Machine::new();
        let waits = machine.grant(1, None);
        let unseen = machine.grant(2, None);
        machine.left_running(unseen, "bash_2");
        let mut watch = IdleWatch::new();
        let mut due = Vec::new();
        for _ in 0..400 {
            machine.run(1);
            let table = machine.table();
            let held = machine.ledger.held_while_idle();
            due = watch.observe(
                machine.ledger.leases(),
                &machine.snapshot(),
                &table,
                after,
                &held,
            );
            assert!(due.iter().all(|(id, _)| *id != waits));
        }
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].0, unseen);
    }

    #[test]
    fn test_quick_overruns_leave_automatic_leases_alone() {
        let quick = allot_shared::types::JobProfile {
            est_secs: 5,
            ..profile(4.0, 2_048)
        };
        let explicit = active_lease(1, SESSION, quick);
        let automatic = Lease {
            automatic: Some(AutomaticCall::new(tool(2))),
            ..active_lease(2, SESSION, quick)
        };
        assert_eq!(
            quick_overruns(&[explicit, automatic], 600_000),
            [LeaseId(1)]
        );
    }

    #[test]
    fn test_holder_exit_ends_the_lease() {
        let mut machine = Machine::new();
        machine.grant(1, None);
        machine.start_command(20);
        machine.run(5);
        machine.exit(holder(SESSION).pid);
        machine.run(3);
        assert!(machine.ledger.leases().is_empty());
    }

    #[test]
    fn test_explicit_leases_take_no_part() {
        let mut machine = Machine::new();
        let lease = queued_lease(1, SESSION, profile(1.0, 100), LeaseKind::Normal, 0);
        let lease = Lease {
            expires_at_ms: i64::MAX,
            ..lease
        };
        machine.ledger.enqueue(lease).unwrap();
        machine.tick();
        let session = holder(SESSION).session;
        let report = LeaseBinding::of_call(tool(1), machine.now_ms());
        machine.ledger.bind(LeaseId(1), &session, report).unwrap();
        assert_eq!(machine.ledger.lease_of_call(&session, &tool(1)), None);
        let now_ms = machine.now_ms();
        let left = machine
            .ledger
            .call_left_running(&session, &tool(1), "bash_1", now_ms);
        assert_eq!(left, None);
        machine.interrupt();
        machine.stop(None, &[]);
        machine.start_command(20);
        assert!(machine.run(WAIT_LIMIT_MS / 1_000 + 60).is_empty());
        let lease = machine.lease(LeaseId(1));
        assert!(!lease.bindings[0].ended);
        assert_eq!(lease.bindings[0].root, None);
    }

    #[test]
    fn test_runbook_states_the_limits_and_reasons_of_automatic_leases() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/runbook.md");
        let text = std::fs::read_to_string(path).unwrap();
        let (_, after) = text.split_once("\n## Automatic leases\n").unwrap();
        let section = after.split("\n## ").next().unwrap().replace('\n', " ");
        let section = section.split_whitespace().collect::<Vec<_>>().join(" ");
        let facts = [
            format!("{} minutes", WAIT_LIMIT_MS / 60_000),
            format!("at most {}", allot_shared::config::MAX_HOOK_WAIT_SECS),
            format!(
                "({}, at most",
                allot_shared::config::Config::default().hook.wait_secs
            ),
            format!("\"{}\"", CallEnd::NotStarted.reason()),
        ];
        for fact in facts {
            assert!(section.contains(&fact), "the runbook lacks `{fact}`");
        }
    }
}
