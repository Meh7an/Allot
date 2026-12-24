using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Links;

namespace Allot.Tray.Core.ViewModels;

public enum HeaderGlyph
{
    /// <summary>
    /// The dimmed mark.
    /// </summary>
    Idle,

    /// <summary>
    /// The solid mark: a job runs, or a benchmark runs alone.
    /// </summary>
    Busy,

    /// <summary>
    /// Red error icon: the service is not serving state.
    /// </summary>
    Error,
}

public enum JobGroupKind
{
    Benchmark,
    Running,
    Waiting,
}

/// <summary>
/// Where the live benchmark stands, as the summary words it.
/// </summary>
public enum BenchmarkPhase
{
    /// <summary>
    /// Queued while other leases finish, or queued behind other requests.
    /// </summary>
    Draining,

    /// <summary>
    /// The machine has drained and its background load is being measured.
    /// </summary>
    WaitingForQuiet,

    /// <summary>
    /// Granted; it has the machine to itself.
    /// </summary>
    RunningAlone,
}

public sealed record HeaderViewModel(HeaderGlyph Glyph, string Summary);

/// <summary>
/// The strip at the top of a card that names the job's session.
/// </summary>
/// <param name="ShortId">The session ID's first 8 characters.</param>
/// <param name="Project">The project folder name, or empty.</param>
/// <param name="ProjectPath">The full working directory, for the project's tooltip.</param>
/// <param name="Usage">Live session usage, or empty when the session is not registered.</param>
/// <param name="Gaps">Why the usage may miss load (<see cref="Format.Gaps"/>), or empty when the
/// measurement is complete.</param>
/// <param name="CwdOpenable">The path is whole and may be opened: the session's
/// <c>cwd_openable</c>, or a finished run's. A lease's own cwd carries no such flag, so a strip
/// that falls back to it is never openable.</param>
public sealed record SessionStrip(
    string ShortId,
    string Project,
    string ProjectPath,
    string Usage,
    string Gaps = "",
    bool CwdOpenable = false);

/// <summary>
/// One card. Exactly one of <paramref name="Active"/>, <paramref name="Queued"/> and
/// <paramref name="Finished"/> is set.
/// </summary>
/// <param name="Id">The job's lease ID.</param>
/// <param name="Command">The command, from the lease's label.</param>
/// <param name="Session">The session strip.</param>
/// <param name="Active">The running job, with the process shown for it.</param>
/// <param name="Queued">The waiting request, with its position and verdict.</param>
/// <param name="Finished">A benchmark that finished on its own a moment ago.</param>
/// <param name="Card">The job row's text and state at the snapshot's moment.</param>
/// <param name="Ending">Stopped or removed in this flyout and still showing its final state,
/// or a finished benchmark; it no longer counts in the summary.</param>
/// <param name="LinkRow">What kind of row its links follow: a live running job, a queued
/// request, or a run that is over (ended, finished, or last known state).</param>
public sealed record JobItem(
    long Id,
    string Command,
    SessionStrip Session,
    ActiveJob? Active,
    QueuedJob? Queued,
    RecentRun? Finished,
    JobCard Card,
    bool Ending,
    LinkRow LinkRow = LinkRow.Recent)
{
    /// <summary>
    /// The holder and its running ancestors, for bringing the host app forward; empty unless
    /// the row is a live running job.
    /// </summary>
    public IReadOnlyList<HostProcess> HostChain =>
        LinkRow == LinkRow.Active ? Active?.HostChain ?? [] : [];
}

public sealed record JobGroup(JobGroupKind Kind, string Heading, IReadOnlyList<JobItem> Jobs);

/// <summary>
/// The plain <c>Idle · N  ids  usage</c> line after the groups.
/// </summary>
/// <param name="Label">For example <c>Idle · 2</c>.</param>
/// <param name="Ids">Short session IDs separated by two spaces.</param>
/// <param name="Usage">Live usage, shown only when exactly one session is idle.</param>
public sealed record IdleLine(string Label, string Ids, string Usage);

/// <summary>
/// The plain <c>No lease · N  ids  usage</c> line after the Idle line: sessions whose load runs
/// with no active lease.
/// </summary>
/// <param name="Label">For example <c>No lease · 2</c>.</param>
/// <param name="Ids">Short session IDs separated by two spaces.</param>
/// <param name="Usage">Live usage, shown only when exactly one session is listed.</param>
/// <param name="Details">One line per session, in the order of <paramref name="Ids"/>: the
/// line's tooltip and accessible name.</param>
public sealed record UnleasedLine(
    string Label,
    string Ids,
    string Usage,
    IReadOnlyList<string> Details);

/// <summary>
/// One row of the Recently finished card.
/// </summary>
/// <param name="Command">The command as it ran.</param>
/// <param name="ShortId">The session's short ID, or empty for runs recorded before sessions
/// were.</param>
/// <param name="Meta">Run time and age, for example <c>4:52 · 4 min ago</c>.</param>
/// <param name="Stats">Median and max of the job's runs (<see cref="Format.Stats"/>), or empty
/// below <see cref="FlyoutSnapshot.StatsMinRuns"/> runs.</param>
/// <param name="First">The first row, which has no separator above it.</param>
public sealed record RecentLine(
    string Command,
    string ShortId,
    string Meta,
    string Stats,
    bool First);

/// <summary>
/// The tray app's side of the first-run card.
/// </summary>
/// <param name="Done">Done was pressed (<c>tray.json</c>).</param>
/// <param name="LaunchAtLogon">The autostart entry is on.</param>
/// <param name="NotificationsOff">Windows has Allot's toasts turned off.</param>
public sealed record FirstRunState(bool Done, bool LaunchAtLogon, bool NotificationsOff = false);

/// <summary>
/// The first-run card (handoff section 4).
/// </summary>
/// <param name="LaunchAtLogon">The state of its Launch at logon switch.</param>
/// <param name="NotificationsOff">It shows the "Turned off in Windows Settings" line.</param>
public sealed record WelcomeCard(bool LaunchAtLogon, bool NotificationsOff = false);

/// <summary>
/// Everything the flyout header and job list show for one poll, built by a pure function so that
/// every string is testable. The window layer updates only what changed between snapshots.
/// </summary>
/// <param name="Header">The header glyph and summary.</param>
/// <param name="Groups">Benchmark, Running and Waiting, in that order, each only when it has
/// jobs.</param>
/// <param name="Idle">The idle line, or <c>null</c> when no session is idle.</param>
/// <param name="Recent">Recently finished runs, newest first; only while no job runs or
/// waits.</param>
/// <param name="ShowNothing">The "No jobs running or waiting." line: the service runs, and there
/// are no jobs, no recent runs and no first-run card.</param>
/// <param name="Benchmark">The live benchmark's phase, or <c>null</c> without one.</param>
/// <param name="IsLastKnown">The jobs come from the last state allotd served before it went away;
/// they show dimmed and without actions.</param>
/// <param name="Welcome">The first-run card, shown while no session has ever connected and Done
/// was not pressed; never for last known state.</param>
/// <param name="Unleased">The No lease line, or <c>null</c> when no session has an open
/// unleased-load notice.</param>
public sealed record FlyoutSnapshot(
    HeaderViewModel Header,
    IReadOnlyList<JobGroup> Groups,
    IdleLine? Idle,
    IReadOnlyList<RecentLine> Recent,
    bool ShowNothing,
    BenchmarkPhase? Benchmark,
    bool IsLastKnown,
    WelcomeCard? Welcome,
    UnleasedLine? Unleased = null)
{
    /// <summary>
    /// The fewest runs whose statistics a Recently finished row shows: the median and max of a
    /// single run only repeat that run.
    /// </summary>
    public const uint StatsMinRuns = 2;

    // How long a benchmark that finished on its own keeps its card.
    private const long FinishedHoldMs = 60_000;

    private static readonly Dictionary<long, StopView> NoStops = [];
    private static readonly Dictionary<long, AnswerView> NoAnswers = [];

    /// <param name="status">The service status of the latest poll.</param>
    /// <param name="state">The latest state, or the last known one while allotd is not
    /// running.</param>
    /// <param name="stops">Kills and removals of this flyout by lease; ended ones show Stopped
    /// or Removed and no longer count. Ignored for last known state.</param>
    /// <param name="nowMs">The moment times are shown for, in the daemon's clock; the state's
    /// own time when <c>null</c>. Last known state always shows its own time.</param>
    /// <param name="firstRun">Done and the autostart entry, for the first-run card; no card when
    /// <c>null</c>.</param>
    /// <param name="answers">Answers to resizes of this flyout by lease. Ignored for last known
    /// state.</param>
    public static FlyoutSnapshot From(
        ServiceStatus status,
        UiState? state,
        IReadOnlyDictionary<long, StopView>? stops = null,
        long? nowMs = null,
        FirstRunState? firstRun = null,
        IReadOnlyDictionary<long, AnswerView>? answers = null)
    {
        var lastKnown = status != ServiceStatus.Running;
        stops = lastKnown || stops is null ? NoStops : stops;
        answers = lastKnown || answers is null ? NoAnswers : answers;
        var now = lastKnown ? state?.GeneratedAtMs ?? 0 : nowMs ?? state?.GeneratedAtMs ?? 0;
        var sessions = new Dictionary<string, UiSession>(StringComparer.Ordinal);
        foreach (var session in state?.Sessions ?? [])
        {
            _ = sessions.TryAdd(session.Session, session);
        }

        var active = state?.Active ?? [];
        var runningSessions = active.Select(job => job.Lease.Holder.Session)
            .ToHashSet(StringComparer.Ordinal);
        // A stopped or removed benchmark no longer holds anything back.
        var benchmarkAhead = active.Any(job => IsBenchmark(job.Lease) && !Ending(job.Lease));
        var othersActive = active.Any(job => !Ending(job.Lease));

        var benchmark = new List<JobItem>();
        var running = new List<JobItem>();
        var waiting = new List<JobItem>();
        foreach (var job in active)
        {
            var lease = job.Lease;
            var strip = Strip(lease.Holder.Session, lease.Cwd, false, sessions, alsoRunning: false);
            var card = JobCard.ForActive(
                job,
                now,
                lastKnown,
                StopOf(lease),
                answers.GetValueOrDefault(lease.Id));
            var ending = Ending(lease);
            // Last known state may be stale, and an ended job no longer runs in its app.
            var linkRow = lastKnown || card.IsEnded ? LinkRow.Recent : LinkRow.Active;
            var item = new JobItem(
                lease.Id, lease.Label, strip, job, null, null, card, ending, linkRow);
            (IsBenchmark(lease) ? benchmark : running).Add(item);
        }

        foreach (var job in state?.Queue ?? [])
        {
            var lease = job.Lease;
            var alsoRunning = runningSessions.Contains(lease.Holder.Session);
            var strip = Strip(lease.Holder.Session, lease.Cwd, false, sessions, alsoRunning);
            var afterBenchmark = benchmarkAhead && !IsBenchmark(lease);
            var card = JobCard.ForQueued(
                job,
                now,
                afterBenchmark,
                lastKnown,
                StopOf(lease),
                othersActive);
            var ending = Ending(lease);
            var linkRow = card.IsEnded ? LinkRow.Recent : LinkRow.Queued;
            var item = new JobItem(
                lease.Id, lease.Label, strip, null, job, null, card, ending, linkRow);
            (IsBenchmark(lease) ? benchmark : waiting).Add(item);
            benchmarkAhead |= IsBenchmark(lease) && !ending;
        }

        benchmark.AddRange(FinishedOf(state, sessions, now));

        var groups = new List<JobGroup>();
        AddGroup(groups, JobGroupKind.Benchmark, "Benchmark", benchmark);
        AddGroup(groups, JobGroupKind.Running, Counted("Running", running), running);
        AddGroup(groups, JobGroupKind.Waiting, Counted("Waiting", waiting), waiting);

        var phase = PhaseOf(benchmark);
        var header = HeaderOf(status, Alive(running), Alive(waiting), phase);
        var idle = IdleOf(state, sessions);
        var unleased = UnleasedOf(state, sessions, now);
        var recent = groups.Count == 0 ? RecentOf(state, now) : [];
        var welcome = !lastKnown && state is { FirstSessionAtMs: null }
            && firstRun is { Done: false }
                ? new WelcomeCard(firstRun.LaunchAtLogon, firstRun.NotificationsOff)
                : null;
        var nothing = !lastKnown && groups.Count == 0 && recent.Count == 0 && welcome is null;
        return new FlyoutSnapshot(
            header,
            groups,
            idle,
            recent,
            nothing,
            phase,
            lastKnown,
            welcome,
            unleased);

        StopView? StopOf(Lease lease) => stops.GetValueOrDefault(lease.Id);

        bool Ending(Lease lease) => StopOf(lease)?.Phase == StopPhase.Ended;
    }

    private static HeaderViewModel HeaderOf(
        ServiceStatus status,
        int running,
        int waiting,
        BenchmarkPhase? phase)
    {
        switch (status)
        {
            case ServiceStatus.Starting:
                return new HeaderViewModel(HeaderGlyph.Error, "Starting service…");
            case ServiceStatus.Stopped:
                return new HeaderViewModel(HeaderGlyph.Error, "Service stopped");
            case ServiceStatus.Incompatible:
                return new HeaderViewModel(HeaderGlyph.Error, "Service needs an update");
            default:
                break;
        }

        var glyph = running > 0 || phase == BenchmarkPhase.RunningAlone
            ? HeaderGlyph.Busy
            : HeaderGlyph.Idle;
        var summary = phase switch
        {
            BenchmarkPhase.Draining when running > 0 => $"{running} running · benchmark waiting",
            BenchmarkPhase.Draining => "Benchmark waiting",
            BenchmarkPhase.WaitingForQuiet => "Benchmark waiting for quiet",
            BenchmarkPhase.RunningAlone => "Benchmark running alone",
            _ => Counts(running, waiting),
        };
        return new HeaderViewModel(glyph, summary);
    }

    private static string Counts(int running, int waiting)
    {
        var parts = new List<string>(2);
        if (running > 0)
        {
            parts.Add($"{running} running");
        }

        if (waiting > 0)
        {
            parts.Add($"{waiting} waiting");
        }

        return parts.Count == 0 ? "Idle" : string.Join(" · ", parts);
    }

    // An active benchmark runs alone; a queued one either drains the machine or, once it is at
    // the head and drained, measures the background load.
    private static BenchmarkPhase? PhaseOf(List<JobItem> benchmark)
    {
        var alive = benchmark.Where(item => !item.Ending).ToList();
        if (alive.Count == 0)
        {
            return null;
        }

        if (alive.Any(item => item.Active is not null))
        {
            return BenchmarkPhase.RunningAlone;
        }

        return alive[0].Queued?.Verdict.Benchmark switch
        {
            BenchmarkProgress.Measuring or BenchmarkProgress.Noisy =>
                BenchmarkPhase.WaitingForQuiet,
            _ => BenchmarkPhase.Draining,
        };
    }

    private static IdleLine? IdleOf(UiState? state, Dictionary<string, UiSession> sessions)
    {
        if (state is null)
        {
            return null;
        }

        var busy = state.Active.Select(job => job.Lease.Holder.Session)
            .Concat(state.Queue.Select(job => job.Lease.Holder.Session))
            .ToHashSet(StringComparer.Ordinal);
        var idle = sessions.Values
            .Where(session => !busy.Contains(session.Session) && session.Unleased is null)
            .ToList();
        if (idle.Count == 0)
        {
            return null;
        }

        var ids = string.Join("  ", idle.Select(session => Format.ShortId(session.Session)));
        var usage = idle.Count == 1 ? Format.Usage(idle[0].Usage) : "";
        return new IdleLine($"Idle · {idle.Count}", ids, usage);
    }

    // A queued lease does not cover a session's unleased load, so only the notice decides.
    private static UnleasedLine? UnleasedOf(
        UiState? state,
        Dictionary<string, UiSession> sessions,
        long now)
    {
        if (state is null)
        {
            return null;
        }

        var listed = sessions.Values.Where(session => session.Unleased is not null).ToList();
        if (listed.Count == 0)
        {
            return null;
        }

        var ids = string.Join("  ", listed.Select(session => Format.ShortId(session.Session)));
        var usage = listed.Count == 1 ? Format.Usage(listed[0].Usage) : "";
        var details = listed.Select(session => Format.Unleased(session, now)).ToList();
        return new UnleasedLine($"No lease · {listed.Count}", ids, usage, details);
    }

    // Benchmarks that finished on their own in the last FinishedHoldMs, from allotd's recent runs,
    // so the card survives a tray restart. A killed one already showed Stopped instead.
    private static IEnumerable<JobItem> FinishedOf(
        UiState? state,
        Dictionary<string, UiSession> sessions,
        long now)
    {
        if (state is null)
        {
            yield break;
        }

        var live = state.Active.Select(job => job.Lease.Id)
            .Concat(state.Queue.Select(job => job.Lease.Id))
            .ToHashSet();
        foreach (var run in state.Recent)
        {
            if (run is not { Noise: { } noise, LeaseId: { } id }
                || run.EndCause is not (null or EndCause.Released)
                || now - run.EndedAtMs >= FinishedHoldMs
                || live.Contains(id))
            {
                continue;
            }

            var strip = Strip(
                run.Session ?? "", run.Cwd, run.CwdOpenable, sessions, alsoRunning: false);
            var card = JobCard.ForFinished(run, noise);
            yield return new JobItem(id, run.Command, strip, null, null, run, card, true);
        }
    }

    private static List<RecentLine> RecentOf(UiState? state, long now) =>
        (state?.Recent ?? []).Select((run, index) => new RecentLine(
                run.Command,
                run.Session is null ? "" : Format.ShortId(run.Session),
                $"{Format.Duration((run.EndedAtMs - run.StartedAtMs) / 1000)} · "
                    + Format.Ago(Math.Max(0, now - run.EndedAtMs) / 1000),
                run.Stats is { Runs: >= StatsMinRuns } stats ? Format.Stats(stats) : "",
                index == 0))
            .ToList();

    private static void AddGroup(
        List<JobGroup> groups,
        JobGroupKind kind,
        string heading,
        List<JobItem> jobs)
    {
        if (jobs.Count > 0)
        {
            groups.Add(new JobGroup(kind, heading, jobs));
        }
    }

    // While every card in a group shows Stopped or Removed, the heading keeps their number
    // until they collapse, as the handoff prototype does.
    private static string Counted(string label, List<JobItem> jobs)
    {
        var alive = Alive(jobs);
        return $"{label} · {(alive > 0 ? alive : jobs.Count)}";
    }

    private static int Alive(List<JobItem> jobs) => jobs.Count(item => !item.Ending);

    private static bool IsBenchmark(Lease lease) => lease.Kind == LeaseKind.BenchmarkExclusive;

    // A queued card of a session that also runs a job says so instead of repeating the
    // session's usage, which its running card already shows.
    private static SessionStrip Strip(
        string key,
        string jobCwd,
        bool jobCwdOpenable,
        Dictionary<string, UiSession> sessions,
        bool alsoRunning)
    {
        var session = sessions.GetValueOrDefault(key);
        var (cwd, openable) = session is { Cwd: { Length: > 0 } own }
            ? (own, session.CwdOpenable)
            : (jobCwd, jobCwdOpenable);
        var usage = alsoRunning ? "also running"
            : session is null ? ""
            : Format.Usage(session.Usage);
        var gaps = session is null ? "" : Format.Gaps(session.Gaps);
        return new SessionStrip(
            Format.ShortId(key), Format.Project(cwd), cwd, usage, gaps, openable);
    }
}
