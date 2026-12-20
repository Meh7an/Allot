using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// What the 2 px edge bar along a card's bottom shows.
/// </summary>
public enum EdgeBarTone
{
    /// <summary>
    /// Green: elapsed against the estimate.
    /// </summary>
    Running,

    /// <summary>
    /// Amber and full: past the estimate.
    /// </summary>
    Over,

    /// <summary>
    /// Amber: waited against the expected wait.
    /// </summary>
    Waiting,

    /// <summary>
    /// Amber dashes across the whole card: the wait has no estimate.
    /// </summary>
    WaitingDashed,

    /// <summary>
    /// Gray and still: a stopped job, or last known state while the service is down.
    /// </summary>
    Frozen,

    /// <summary>
    /// No bar and no track: a removed request.
    /// </summary>
    None,
}

public enum CardAction
{
    /// <summary>
    /// A 32 px spacer keeps the layout.
    /// </summary>
    None,

    /// <summary>
    /// The Kill icon button of a running job.
    /// </summary>
    Kill,

    /// <summary>
    /// The red Kill? button that confirms a kill.
    /// </summary>
    Confirm,

    /// <summary>
    /// The Remove text button of a queued request.
    /// </summary>
    Remove,
}

/// <summary>
/// The job row of a card at one moment (handoff section 4).
/// </summary>
/// <param name="Tile">Two-letter initials of the process, or <c>#N</c> for a queued job.</param>
/// <param name="IsQueued">The tile is the dashed queue position.</param>
/// <param name="ExePath">The process executable, whose icon replaces the initials when it can be
/// read; <c>null</c> for queued jobs and unknown paths.</param>
/// <param name="Chip">The class chip label.</param>
/// <param name="ChipTooltip">The chip's tooltip.</param>
/// <param name="IsBenchmark">The chip is the solid purple Benchmark chip.</param>
/// <param name="Strong">The semibold start of the detail line, <c>Stopped</c> or
/// <c>Removed</c>; empty otherwise.</param>
/// <param name="Detail">The detail line's left part, after <paramref name="Strong"/>.</param>
/// <param name="DetailTooltip">The detail's tooltip, or empty for none.</param>
/// <param name="DetailIsDanger">The detail reads in red: the Kill? confirm, or a refusal.</param>
/// <param name="Time">The detail line's right part.</param>
/// <param name="TimeIsWarning">The time reads in amber: past the estimate, or waiting.</param>
/// <param name="BarFraction">How much of the edge bar is filled, from 0 to 1.</param>
/// <param name="BarTone">The edge bar's colour and pattern.</param>
/// <param name="Action">The control at the row's right.</param>
/// <param name="ActionName">The action's accessible name, for example
/// <c>Kill cargo.exe</c>.</param>
/// <param name="IsEnded">The job has ended (stopped, removed, finished, ended by allotd): the tile,
/// command and chip show at 50%.</param>
/// <param name="Icon">The detail line's leading icon; with one, the line wraps instead of
/// truncating.</param>
/// <param name="Steps">A benchmark's Drain / Quiet / Run stepper, or <c>null</c> for none.</param>
/// <param name="Announcement">What Narrator says when a stop ends or is refused, or an answer is
/// refused, for example <c>Stopped cargo.exe · Claude was notified</c>; empty otherwise.</param>
/// <param name="IsStruck">The command is struck through: stopped or removed, not finished.</param>
/// <param name="Answers">The More, Keep and Pin buttons under the detail line, or <c>null</c> for
/// none.</param>
/// <param name="IsAutomatic">The hook took the lease for one Claude command: the Auto chip shows
/// beside the class chip.</param>
public sealed record JobCard(
    string Tile,
    bool IsQueued,
    string? ExePath,
    string Chip,
    string ChipTooltip,
    bool IsBenchmark,
    string Strong,
    string Detail,
    string DetailTooltip,
    bool DetailIsDanger,
    string Time,
    bool TimeIsWarning,
    double BarFraction,
    EdgeBarTone BarTone,
    CardAction Action,
    string ActionName,
    bool IsEnded,
    DetailIcon Icon = DetailIcon.None,
    BenchmarkSteps? Steps = null,
    string Announcement = "",
    bool IsStruck = false,
    AnswerStrip? Answers = null,
    bool IsAutomatic = false)
{
    /// <summary>
    /// The text of the Auto chip, which sits beside the class chip of an automatic lease.
    /// </summary>
    public const string AutoChip = "Auto";

    /// <summary>
    /// The Auto chip's tooltip.
    /// </summary>
    public const string AutoTooltip =
        "Automatic lease: Allot took it for this one Claude command and ends it with the command";

    /// <summary>
    /// What a screen reader says for the Auto chip.
    /// </summary>
    public const string AutoName = "Automatic lease";

    // A queued job this close to its start reads "starts next".
    private const ulong StartsNextSecs = 60;

    /// <param name="job">The running job.</param>
    /// <param name="nowMs">The moment to show, in the daemon's clock.</param>
    /// <param name="lastKnown">The job comes from the last state allotd served before it went
    /// away.</param>
    /// <param name="stop">A Kill under way or done in this flyout, or <c>null</c>; ignored for
    /// last known state.</param>
    /// <param name="answer">An answer to a resize under way or refused in this flyout, or
    /// <c>null</c>; ignored for last known state.</param>
    public static JobCard ForActive(
        ActiveJob job,
        long nowMs,
        bool lastKnown,
        StopView? stop = null,
        AnswerView? answer = null)
    {
        var card = ActiveCard(job, nowMs, lastKnown, stop, answer) with
        {
            IsAutomatic = job.Lease.Automatic is not null,
        };
        if (!card.IsBenchmark)
        {
            return card;
        }

        var lease = job.Lease;
        var elapsed = Seconds(nowMs - (lease.GrantedAtMs ?? lease.RequestedAtMs));
        var status = BenchmarkStatus.ForActive(job, elapsed);
        return Benchmark(card, status, lastKnown, stop is { Kind: StopKind.Kill } ? stop : null);
    }

    /// <summary>
    /// A benchmark that finished on its own: the green check, the run time and its background
    /// noise, every step complete, and no action.
    /// </summary>
    /// <param name="run">The finished run.</param>
    /// <param name="noise">Its background load.</param>
    public static JobCard ForFinished(RecentRun run, NoiseReport noise)
    {
        var status = BenchmarkStatus.ForFinished(run, noise);
        return new JobCard(
            Format.Initials(FirstWord(run.Command)),
            false,
            null,
            "Benchmark",
            "Benchmark",
            true,
            "",
            status.Text,
            "",
            false,
            "",
            false,
            0,
            EdgeBarTone.None,
            CardAction.None,
            "",
            false,
            status.Icon,
            status.Steps);
    }

    private static JobCard ActiveCard(
        ActiveJob job,
        long nowMs,
        bool lastKnown,
        StopView? stop,
        AnswerView? answer)
    {
        var lease = job.Lease;
        var process = job.Process;
        var started = lease.GrantedAtMs ?? lease.RequestedAtMs;
        var elapsed = Seconds(nowMs - started);
        var estimate = (long)lease.Profile.EstSecs;
        var over = estimate > 0 && elapsed > estimate;
        var progress = estimate > 0 ? Fraction(elapsed, estimate) : 0;
        var time = estimate > 0
            ? $"{Format.Duration(elapsed)} / ~{Format.Duration(estimate)}"
            : Format.Duration(elapsed);
        var prefix = process is null ? "" : $"{process.Name} {process.Pid} · ";
        var (chip, chipTooltip, benchmark) = ChipOf(lease);
        var tile = Format.Initials(process?.Name ?? FirstWord(lease.Label));

        if (lastKnown)
        {
            return new JobCard(
                tile,
                false,
                process?.Exe,
                chip,
                chipTooltip,
                benchmark,
                "",
                $"{prefix}was at {time}",
                "",
                false,
                "",
                false,
                progress,
                EdgeBarTone.Frozen,
                CardAction.None,
                "",
                false);
        }

        var reservation = Format.Reservation(lease);
        var full = prefix + reservation;
        // With both sizes short the line is too long for the flyout, so the PID stays in the
        // tooltip.
        var detail = process is not null && Format.IsShortOfBoth(lease)
            ? $"{process.Name} · {reservation}"
            : full;
        var name = process?.Name ?? lease.Label;
        var card = new JobCard(
            tile,
            false,
            process?.Exe,
            chip,
            chipTooltip,
            benchmark,
            "",
            detail,
            full,
            false,
            over ? $"{Format.Duration(elapsed - estimate)} over" : time,
            over,
            over ? 1 : progress,
            over ? EdgeBarTone.Over : EdgeBarTone.Running,
            CardAction.Kill,
            $"Kill {name}",
            false);
        if (EndedOutside(card, stop, started, estimate, nowMs) is { } outside)
        {
            return outside;
        }

        if (stop is not { Kind: StopKind.Kill })
        {
            return stop is null && !benchmark ? Resized(card, job, name, nowMs, answer) : card;
        }

        switch (stop.Phase)
        {
            case StopPhase.Confirming:
                var confirm = $"Stops {process?.Name ?? "the command"} and its child processes";
                return card with
                {
                    Detail = confirm,
                    DetailTooltip = confirm,
                    DetailIsDanger = true,
                    Time = $"{stop.SecondsLeft}s",
                    TimeIsWarning = false,
                    Action = CardAction.Confirm,
                    ActionName = $"Confirm kill {name}",
                };
            case StopPhase.Sending:
                return card with
                {
                    Detail = process is null ? "Stopping…" : $"Stopping {process.Name}…",
                    DetailTooltip = "",
                    Time = "",
                    TimeIsWarning = false,
                    Action = CardAction.None,
                    ActionName = "",
                };
            case StopPhase.Failed:
                return card with
                {
                    Detail = $"Not stopped: {stop.Message}",
                    DetailTooltip = $"Not stopped: {stop.Message}",
                    DetailIsDanger = true,
                    Announcement = $"{name} not stopped: {stop.Message}",
                };
            default:
                var ran = Seconds((stop.EndedAtMs ?? nowMs) - started);
                return card with
                {
                    Strong = "Stopped",
                    Detail = Notified(stop.Message),
                    DetailTooltip = "",
                    Time = $"at {Format.Duration(ran)}",
                    TimeIsWarning = false,
                    BarFraction = estimate > 0 ? Fraction(ran, estimate) : 0,
                    BarTone = EdgeBarTone.Frozen,
                    Action = CardAction.None,
                    ActionName = "",
                    IsEnded = true,
                    IsStruck = true,
                    Announcement = $"Stopped {name}{Notified(stop.Message)}",
                };
        }
    }

    // A running card with a resize, or a hold left by an answer: the detail line becomes the
    // resize line, with the usual text in its tooltip, and allotd's measured resize gets the
    // answer strip until the run is held.
    private static JobCard Resized(
        JobCard card,
        ActiveJob job,
        string name,
        long nowMs,
        AnswerView? answer)
    {
        if (answer is { Phase: AnswerPhase.Sending })
        {
            return card with
            {
                Detail = "Answering…",
                DetailTooltip = "",
                Icon = DetailIcon.Resize,
                Action = CardAction.None,
                ActionName = "",
            };
        }

        var lease = job.Lease;
        var hold = lease.ResizeHold;
        var last = lease.Resizes.Count > 0 ? lease.Resizes[^1] : null;
        var change = last is null ? null : ResizeChange.Of(last);
        var text = ResizeText(hold, change, lease.Profile);
        if (text.Length == 0 && answer is null)
        {
            return card;
        }

        var tooltip = card.DetailTooltip;
        if (hold is null && last is not null && change is not null)
        {
            var ago = Format.Minutes((ulong)Seconds(nowMs - last.AtMs));
            tooltip += $"\n{change.Verb} by allotd {ago} ago{change.UsedInTooltip}";
        }
        else if (hold == ResizeHold.Held)
        {
            tooltip += "\nallotd no longer resizes this run";
        }
        else if (hold == ResizeHold.Pinned)
        {
            // A pin may hold cores only, which the lease does not say.
            tooltip += "\nEvery run of this job reserves its pinned size";
        }

        card = card with { Detail = text, DetailTooltip = tooltip, Icon = DetailIcon.Resize };
        if (hold is null && last is not null && change is { IsMeasured: true }
            && lease is { Kind: LeaseKind.Normal, MinCores: not null })
        {
            card = card with { Answers = Strip(lease, last, name) };
        }

        return answer is not { Phase: AnswerPhase.Failed }
            ? card
            : card with
            {
                Detail = $"Not answered: {answer.Message}",
                DetailTooltip = $"Not answered: {answer.Message}",
                DetailIsDanger = true,
                Announcement = $"{name} not answered: {answer.Message}",
            };
    }

    private static string ResizeText(ResizeHold? hold, ResizeChange? change, JobProfile now)
    {
        return hold switch
        {
            ResizeHold.Pinned => $"Pinned at {Held(now)}",
            ResizeHold.Held => $"Kept at {Held(now)}",
            null => change?.Line ?? "",
            _ => change?.PlainLine ?? "",
        };
    }

    // The size a held run keeps: `8 cores · 4 GB`, without RAM when it reserves none.
    private static string Held(JobProfile size) =>
        size.RamMb > 0
            ? $"{Format.Cores(size.Cores)} · {Format.Size(size.RamMb)} GB"
            : Format.Cores(size.Cores);

    private static AnswerStrip Strip(Lease lease, LeaseResize last, string name)
    {
        var held = lease.Profile;
        var asked = held with
        {
            Cores = lease.AskedCores ?? held.Cores,
            RamMb = lease.AskedRamMb ?? held.RamMb,
        };
        var pinned = Format.SizeText(asked.Cores, asked.RamMb);
        var back = ResizeChange.SizeBefore(last);
        var keep = new AnswerButton(
            ResizeAnswer.Keep,
            "Keep",
            $"Keep {name} at {back}",
            $"Go back to {back} as room allows, and stop resizing this run");
        var pin = new AnswerButton(
            ResizeAnswer.Pin,
            $"Pin {Held(asked)}",
            $"Pin {name} to {pinned}",
            $"Every run of this job reserves {pinned} and is never lowered");
        return new AnswerStrip(More(held, asked, name), keep, pin);
    }

    // More names only what the job is short of, or is null when it holds all it asked for.
    private static AnswerButton? More(JobProfile held, JobProfile asked, string name)
    {
        float? cores = asked.Cores > held.Cores ? asked.Cores : null;
        ulong? ramMb = asked.RamMb > held.RamMb ? asked.RamMb : null;
        var what = (cores, ramMb) switch
        {
            (not null, not null) => "cores and RAM",
            (not null, null) => "cores",
            (null, not null) => "RAM",
            _ => null,
        };
        var size = Format.SizeText(cores, ramMb);
        return what is null
            ? null
            : new AnswerButton(
                ResizeAnswer.More,
                "More",
                $"More {what} for {name}",
                $"Grow to {size} as room allows, and stop resizing this run");
    }

    /// <param name="job">The waiting request.</param>
    /// <param name="nowMs">The moment to show, in the daemon's clock.</param>
    /// <param name="afterBenchmark">A benchmark runs or waits ahead of it.</param>
    /// <param name="lastKnown">The job comes from the last state allotd served before it went
    /// away.</param>
    /// <param name="stop">A Remove under way or done in this flyout, or <c>null</c>; ignored
    /// for last known state.</param>
    /// <param name="othersActive">Another lease is active, which a queued benchmark drains.</param>
    public static JobCard ForQueued(
        QueuedJob job,
        long nowMs,
        bool afterBenchmark,
        bool lastKnown,
        StopView? stop = null,
        bool othersActive = false)
    {
        var card = QueuedCard(job, nowMs, afterBenchmark, lastKnown, stop) with
        {
            IsAutomatic = job.Lease.Automatic is not null,
        };
        return card.IsBenchmark
            ? Benchmark(
                card,
                BenchmarkStatus.ForQueued(job, othersActive),
                lastKnown,
                stop is { Kind: StopKind.Remove } ? stop : null)
            : card;
    }

    private static JobCard QueuedCard(
        QueuedJob job,
        long nowMs,
        bool afterBenchmark,
        bool lastKnown,
        StopView? stop)
    {
        var lease = job.Lease;
        var waited = Seconds(nowMs - lease.RequestedAtMs);
        var left = job.Verdict.WaitEstimateSecs;
        var (chip, chipTooltip, benchmark) = ChipOf(lease);

        string time;
        double fraction;
        var tone = EdgeBarTone.Waiting;
        if (afterBenchmark)
        {
            (time, fraction, tone) =
                ($"{Format.Duration(waited)} · after benchmark", 1, EdgeBarTone.WaitingDashed);
        }
        else if (job.Position == 1 && (job.Verdict.Fits || left <= StartsNextSecs))
        {
            time = left is { } soon ? $"starts next · ~{Format.Minutes(soon)}" : "starts next";
            fraction = left is { } rest ? Fraction(waited, waited + (long)rest) : 1;
        }
        else if (left is { } rest)
        {
            var total = waited + (long)rest;
            time = $"{Format.Duration(waited)} / ~{Format.Minutes((ulong)total)}";
            fraction = Fraction(waited, total);
        }
        else
        {
            (time, fraction, tone) =
                ($"{Format.Duration(waited)} · depends on queue", 1, EdgeBarTone.WaitingDashed);
        }

        var card = new JobCard(
            $"#{job.Position}",
            true,
            null,
            chip,
            chipTooltip,
            benchmark,
            "",
            Format.Reservation(lease.Profile),
            "",
            false,
            time,
            true,
            fraction,
            lastKnown ? EdgeBarTone.Frozen : tone,
            lastKnown ? CardAction.None : CardAction.Remove,
            lastKnown ? "" : $"Remove {lease.Label} from queue",
            false);
        if (lastKnown || stop is not { Kind: StopKind.Remove })
        {
            return card;
        }

        return stop.Phase switch
        {
            StopPhase.Sending => card with
            {
                Detail = "Removing…",
                Action = CardAction.None,
                ActionName = "",
            },
            StopPhase.Failed => card with
            {
                Detail = $"Not removed: {stop.Message}",
                DetailTooltip = $"Not removed: {stop.Message}",
                DetailIsDanger = true,
                Announcement = $"{lease.Label} not removed: {stop.Message}",
            },
            StopPhase.Ended => card with
            {
                Strong = "Removed",
                Detail = Notified(stop.Message),
                Time = "",
                TimeIsWarning = false,
                BarFraction = 0,
                BarTone = EdgeBarTone.None,
                Action = CardAction.None,
                ActionName = "",
                IsEnded = true,
                IsStruck = true,
                Announcement = $"Removed {lease.Label}{Notified(stop.Message)}",
            },
            _ => card,
        };
    }

    // A benchmark shows its progress on the stepper instead of an edge bar, and its status line
    // instead of the reservation. While a stop is under way the stepper stays and the line is
    // the stop's; once stopped or removed, and in last known state, only the plain line is left,
    // without a time, as in the prototype.
    private static JobCard Benchmark(
        JobCard card,
        BenchmarkStatus status,
        bool lastKnown,
        StopView? stop)
    {
        card = card with { BarFraction = 0, BarTone = EdgeBarTone.None };
        if (card.IsEnded)
        {
            return card with { Time = "" };
        }

        if (lastKnown)
        {
            return card;
        }

        if (stop is not null)
        {
            return card with
            {
                Time = stop.Phase == StopPhase.Confirming ? card.Time : "",
                TimeIsWarning = false,
                Steps = status.Steps,
            };
        }

        return card with
        {
            Detail = status.Text,
            DetailTooltip = "",
            Time = "",
            TimeIsWarning = false,
            Icon = status.Icon,
            Steps = status.Steps,
        };
    }

    /// <summary>
    /// A job that ended without this flyout stopping it, held like Stopped:
    /// Finished with the green check and its run time, not struck through; a kill from
    /// elsewhere reads as a stop; allotd's own end gives its reason.
    /// </summary>
    /// <returns>The held card, or <c>null</c> when <paramref name="stop"/> is no such
    /// end.</returns>
    private static JobCard? EndedOutside(
        JobCard card,
        StopView? stop,
        long started,
        long estimate,
        long nowMs)
    {
        if (stop is not { Phase: StopPhase.Ended }
            || stop.Kind is not (StopKind.Finished or StopKind.KilledOutside
                or StopKind.EndedByRhd))
        {
            return null;
        }

        var ran = Seconds((stop.EndedAtMs ?? nowMs) - started);
        var ended = card with
        {
            DetailTooltip = "",
            Time = $"at {Format.Duration(ran)}",
            TimeIsWarning = false,
            BarFraction = estimate > 0 ? Fraction(ran, estimate) : 0,
            BarTone = EdgeBarTone.Frozen,
            Action = CardAction.None,
            ActionName = "",
            IsEnded = true,
        };
        return stop.Kind switch
        {
            StopKind.Finished => ended with
            {
                Strong = "Finished",
                Detail = $" · {Format.Duration(ran)}",
                Time = "",
                Icon = DetailIcon.Check,
            },
            StopKind.KilledOutside => ended with
            {
                Strong = "Stopped outside the flyout",
                Detail = Notified(""),
                IsStruck = true,
            },
            _ => ended with
            {
                Strong = "Ended by allotd",
                Detail = stop.Message.Length == 0 ? "" : $" · {stop.Message}",
                DetailTooltip = stop.Message,
            },
        };
    }

    private static string Notified(string note) =>
        note.Length == 0 ? " · Claude was notified" : $" · {note} · Claude was notified";

    private static (string Label, string Tooltip, bool IsBenchmark) ChipOf(Lease lease)
    {
        if (lease.Kind == LeaseKind.BenchmarkExclusive)
        {
            return ("Benchmark", "Benchmark", true);
        }

        var label = lease.Class switch
        {
            JobClass.CpuHeavy => "CPU heavy",
            JobClass.GpuHeavy => "GPU heavy",
            JobClass.Mixed => "Mixed",
            JobClass.Light => "Light",
            _ => "Custom",
        };
        return (label, lease.Class is null ? "Custom reservation" : label, false);
    }

    private static long Seconds(long milliseconds) => Math.Max(0, milliseconds / 1000);

    private static double Fraction(long part, long whole) =>
        whole <= 0 ? 1 : Math.Clamp((double)part / whole, 0, 1);

    private static string FirstWord(string command)
    {
        var trimmed = command.TrimStart();
        var end = trimmed.IndexOf(' ', StringComparison.Ordinal);
        return end < 0 ? trimmed : trimmed[..end];
    }
}
