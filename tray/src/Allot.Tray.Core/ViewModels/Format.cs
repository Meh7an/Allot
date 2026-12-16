using System.Globalization;

using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// Text shared by several view models. Numbers use the invariant culture: the UI is English, and
/// a decimal comma would read as a list separator next to the handoff's middle dots.
/// </summary>
public static class Format
{
    private const int ShortIdLength = 8;
    private const int InitialsLength = 2;

    /// <summary>
    /// The 8-character prefix the flyout shows for a session UUID.
    /// </summary>
    public static string ShortId(string session) =>
        session.Length <= ShortIdLength ? session : session[..ShortIdLength];

    /// <summary>
    /// The project folder: the last segment of a working directory, or empty without one.
    /// </summary>
    public static string Project(string? cwd)
    {
        if (string.IsNullOrEmpty(cwd))
        {
            return "";
        }

        var trimmed = cwd.TrimEnd('\\', '/');
        var separator = trimmed.LastIndexOfAny(['\\', '/']);
        return separator < 0 ? trimmed : trimmed[(separator + 1)..];
    }

    /// <summary>
    /// Live usage as <c>7.8 cores · 2.9 GB</c>.
    /// </summary>
    public static string Usage(ResourceUsage usage) =>
        string.Create(
            CultureInfo.InvariantCulture,
            $"{usage.Cores:0.0} cores · {Gigabytes(usage.RamMb)} GB");

    /// <summary>
    /// What a No lease line says of one session:
    /// <c>b81d44f0 · ml-trainer · about 3.5 cores for 4 min · python.exe · Claude was told</c>.
    /// The project and the busiest process are left out when unknown.
    /// </summary>
    /// <param name="session">A session with an open unleased-load notice.</param>
    /// <param name="nowMs">The moment the time since the load began is counted to.</param>
    public static string Unleased(UiSession session, long nowMs)
    {
        var parts = new List<string>(5) { ShortId(session.Session) };
        var project = Project(session.Cwd);
        if (project.Length > 0)
        {
            parts.Add(project);
        }

        var notice = session.Unleased;
        if (notice?.Load is { } load)
        {
            var seconds = (ulong)Math.Max(0, (nowMs - load.SinceMs) / 1000);
            parts.Add($"about {Cores(load.Cores)} for {Minutes(seconds)}");
            if (load.Busiest is { Name.Length: > 0 } busiest)
            {
                parts.Add(busiest.Name);
            }
        }

        parts.Add(notice?.DeliveredAtMs is null ? "Claude not told yet" : "Claude was told");
        return string.Join(" · ", parts);
    }

    /// <summary>
    /// The strip's measurement warning: <c>Measurement may be incomplete: </c> and each cause's
    /// text, separated by <c>; </c>. Empty without gaps.
    /// </summary>
    public static string Gaps(IReadOnlyList<MeasurementGap> gaps)
    {
        var causes = gaps.Select(Cause).Distinct(StringComparer.Ordinal).ToList();
        return causes.Count == 0
            ? ""
            : $"Measurement may be incomplete: {string.Join("; ", causes)}";
    }

    private static string Cause(MeasurementGap gap) => gap.Cause switch
    {
        GapCause.NoHolderJob =>
            "the session is not in a job, so work that leaves its tree is missed",
        GapCause.LeftJob =>
            $"{NameOr(gap.Name, "a process")} left the session's job, so what it starts is missed",
        GapCause.Launcher =>
            $"{NameOr(gap.Name, "a launcher")} may run work outside the session",
        _ => "allotd reports a cause this panel does not know",
    };

    private static string NameOr(string? name, string fallback) =>
        string.IsNullOrEmpty(name) ? fallback : name;

    /// <summary>
    /// Megabytes as gigabytes with one decimal, divided by 1024 as Task Manager does.
    /// </summary>
    public static string Gigabytes(ulong megabytes) =>
        (megabytes / 1024.0).ToString("0.0", CultureInfo.InvariantCulture);

    /// <summary>
    /// A reservation as <c>8 cores · 4 GB</c> or <c>2 cores · 4 GB · GPU 80% · 4 GB VRAM</c>.
    /// Cores always show; RAM, GPU and VRAM only when reserved.
    /// </summary>
    public static string Reservation(JobProfile profile) =>
        Reservation(profile, Cores(profile.Cores), $"{Size(profile.RamMb)} GB");

    /// <summary>
    /// A lease's reservation as <see cref="Reservation(JobProfile)"/>, with its cores as
    /// <c>5.6 of 8 cores</c> and its RAM as <c>2 of 4 GB</c> when it holds less than it asked
    /// for.
    /// </summary>
    public static string Reservation(Lease lease) =>
        Reservation(
            lease.Profile,
            Granted(lease.Profile.Cores, lease.AskedCores),
            GrantedRam(lease.Profile.RamMb, lease.AskedRamMb));

    /// <summary>
    /// <c>5.6 of 8 cores</c> when fewer cores were granted than asked for, otherwise
    /// <see cref="Cores"/> of the grant. A lease from before minimums has no asked cores.
    /// </summary>
    public static string Granted(float granted, float? asked)
    {
        return asked is { } wanted && IsShort(granted, wanted)
            ? $"{CoreCount(granted)} of {CoreCount(wanted)} cores"
            : Cores(granted);
    }

    /// <summary>
    /// <c>2 of 4 GB</c> when less RAM was granted than asked for, otherwise <c>2 GB</c>. A lease
    /// from before RAM could shrink has no asked RAM.
    /// </summary>
    public static string GrantedRam(ulong grantedMb, ulong? askedMb) =>
        askedMb is { } wanted && IsShort(grantedMb, wanted)
            ? $"{Size(grantedMb)} of {Size(wanted)} GB"
            : $"{Size(grantedMb)} GB";

    /// <summary>
    /// Whether <see cref="Reservation(Lease)"/> names both the asked cores and the asked RAM.
    /// </summary>
    public static bool IsShortOfBoth(Lease lease) =>
        lease is { AskedCores: { } cores, AskedRamMb: { } ramMb }
        && IsShort(lease.Profile.Cores, cores)
        && IsShort(lease.Profile.RamMb, ramMb);

    // Sizes that read the same are no shortage worth showing.
    private static bool IsShort(float granted, float asked) =>
        asked > granted && CoreCount(asked) != CoreCount(granted);

    private static bool IsShort(ulong grantedMb, ulong askedMb) =>
        askedMb > grantedMb && Size(askedMb) != Size(grantedMb);

    /// <summary>
    /// A size in a sentence: <c>8 cores and 4 GB of RAM</c>, or the one of them that is given;
    /// no RAM reads as none given.
    /// </summary>
    public static string SizeText(float? cores, ulong? ramMb)
    {
        var parts = new List<string>(2);
        if (cores is { } count)
        {
            parts.Add(Cores(count));
        }

        if (ramMb is { } megabytes and > 0)
        {
            parts.Add($"{Size(megabytes)} GB of RAM");
        }

        return string.Join(" and ", parts);
    }

    /// <summary>
    /// Median and max of a job's runs as
    /// <c>median 2.1 cores · 1.2 GB · 3:10   max 3.4 cores · 2 GB · 4:52</c>. GPU and VRAM
    /// show only when some run used them.
    /// </summary>
    public static string Stats(RunStats stats)
    {
        var gpu = stats.Max.GpuPct > 0;
        var vram = stats.Max.VramMb > 0;
        return $"median {Used(stats.Median, gpu, vram)}   max {Used(stats.Max, gpu, vram)}";
    }

    private static string Used(JobProfile used, bool gpu, bool vram)
    {
        var cores = used.Cores is > 0 and < 1
            ? $"{used.Cores.ToString("0.##", CultureInfo.InvariantCulture)} cores"
            : Cores(used.Cores);
        var parts = new List<string>(5) { cores, $"{Size(used.RamMb)} GB" };
        if (gpu)
        {
            parts.Add(string.Create(CultureInfo.InvariantCulture, $"GPU {used.GpuPct:0}%"));
        }

        if (vram)
        {
            parts.Add($"{Size(used.VramMb)} GB VRAM");
        }

        parts.Add(Duration((long)used.EstSecs));
        return string.Join(" · ", parts);
    }

    private static string Reservation(JobProfile profile, string cores, string ram)
    {
        var parts = new List<string>(4) { cores };
        if (profile.RamMb > 0)
        {
            parts.Add(ram);
        }

        if (profile.GpuPct > 0)
        {
            parts.Add(string.Create(CultureInfo.InvariantCulture, $"GPU {profile.GpuPct:0}%"));
        }

        if (profile.VramMb > 0)
        {
            parts.Add($"{Size(profile.VramMb)} GB VRAM");
        }

        return string.Join(" · ", parts);
    }

    /// <summary>
    /// <c>1 core</c>, <c>8 cores</c>, <c>2.5 cores</c>.
    /// </summary>
    public static string Cores(float cores)
    {
        var number = CoreCount(cores);
        return number == "1" ? "1 core" : $"{number} cores";
    }

    /// <summary>
    /// A core count without its unit: <c>8</c>, <c>3.5</c>.
    /// </summary>
    public static string CoreCount(float cores) =>
        cores.ToString("0.#", CultureInfo.InvariantCulture);

    /// <summary>
    /// A duration as <c>3:06</c>, or <c>1:02:03</c> from one hour.
    /// </summary>
    public static string Duration(long seconds)
    {
        seconds = Math.Max(0, seconds);
        var hours = seconds / 3600;
        var minutes = seconds / 60 % 60;
        var rest = seconds % 60;
        return hours > 0
            ? string.Create(CultureInfo.InvariantCulture, $"{hours}:{minutes:00}:{rest:00}")
            : string.Create(CultureInfo.InvariantCulture, $"{seconds / 60}:{rest:00}");
    }

    /// <summary>
    /// A rough wait as <c>2 min</c> or <c>1 h 20 min</c>, rounded to whole minutes and never
    /// less than one.
    /// </summary>
    public static string Minutes(ulong seconds)
    {
        var minutes = Math.Max(1, (long)Math.Round(seconds / 60.0, MidpointRounding.AwayFromZero));
        if (minutes < 60)
        {
            return $"{minutes} min";
        }

        var hours = minutes / 60;
        var rest = minutes % 60;
        return rest == 0 ? $"{hours} h" : $"{hours} h {rest} min";
    }

    /// <summary>
    /// How long ago something ended: <c>just now</c>, <c>4 min ago</c>, <c>2 h ago</c>,
    /// <c>3 d ago</c>.
    /// </summary>
    public static string Ago(long seconds) => seconds switch
    {
        < 60 => "just now",
        < 3600 => $"{seconds / 60} min ago",
        < 86_400 => $"{seconds / 3600} h ago",
        _ => $"{seconds / 86_400} d ago",
    };

    /// <summary>
    /// The two-letter placeholder for a process tile: <c>cargo.exe</c> gives <c>CA</c>. Paths,
    /// quotes and the <c>.exe</c> suffix are ignored; empty when nothing is left.
    /// </summary>
    public static string Initials(string program)
    {
        var name = program.Trim().Trim('"');
        var separator = name.LastIndexOfAny(['\\', '/']);
        if (separator >= 0)
        {
            name = name[(separator + 1)..];
        }

        if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            name = name[..^4];
        }

        var letters = name.Where(char.IsLetterOrDigit).Take(InitialsLength).ToArray();
        return new string(letters).ToUpperInvariant();
    }

    /// <summary>
    /// Megabytes as gigabytes, whole ones without decimals and others with one: <c>4</c>,
    /// <c>1.5</c>.
    /// </summary>
    public static string Size(ulong megabytes) =>
        (megabytes / 1024.0).ToString("0.#", CultureInfo.InvariantCulture);
}
