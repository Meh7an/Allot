using System.Collections.ObjectModel;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Links;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// One entry of the flyout body, in display order: a group heading, a job card, the idle line,
/// the first-run card, the empty line or the Recently finished card. Rows are matched between
/// polls by <see cref="Key"/>, so a row that stays keeps its control and only its changed values
/// update.
/// </summary>
public abstract class FlyoutRow : Observable
{
    public abstract string Key { get; }

    /// <summary>
    /// Copies the values of a freshly built row with the same key.
    /// </summary>
    public abstract void Update(FlyoutRow fresh);
}

public sealed class GroupHeadingRow(JobGroupKind kind, string heading) : FlyoutRow
{
    private string _heading = heading;

    public JobGroupKind Kind { get; } = kind;

    public string Heading
    {
        get => _heading;
        private set => Set(ref _heading, value);
    }

    // Built once: Sync reads keys many times on every update.
    public override string Key { get; } = $"group:{kind}";

    public override void Update(FlyoutRow fresh) => Heading = ((GroupHeadingRow)fresh).Heading;
}

/// <summary>
/// A job card: the session strip, then the job row with its tile, command, chip, action, detail
/// line, time and edge bar. The project name and the command may be links (<see cref="Links"/>),
/// and a link that fails shows a note in place of the detail line.
/// </summary>
public sealed class JobCardRow : FlyoutRow
{
    private string _shortId;
    private string _project;
    private string _projectPath;
    private string _usage;
    private string _gaps;
    private string _command;
    private JobCard _card;
    private LinkRow _linkRow;
    private IReadOnlyList<HostProcess> _hostChain;
    private bool _cwdOpenable;
    private bool _appGone;
    private string? _appName;
    private string _note = "";
    private int _noteToken;

    public JobCardRow(JobItem job)
    {
        LeaseId = job.Id;
        Key = $"job:{job.Id}";
        _shortId = job.Session.ShortId;
        _project = job.Session.Project;
        _projectPath = job.Session.ProjectPath;
        _usage = job.Session.Usage;
        _gaps = job.Session.Gaps;
        _command = job.Command;
        _card = job.Card;
        _linkRow = job.LinkRow;
        _hostChain = job.HostChain;
        _cwdOpenable = job.Session.CwdOpenable;
    }

    public long LeaseId { get; }

    public string ShortId
    {
        get => _shortId;
        private set => Set(ref _shortId, value);
    }

    public string Project
    {
        get => _project;
        private set => Set(ref _project, value);
    }

    /// <summary>
    /// The full working directory, for the project's tooltip.
    /// </summary>
    public string ProjectPath
    {
        get => _projectPath;
        private set => Set(ref _projectPath, value);
    }

    public string Usage
    {
        get => _usage;
        private set => Set(ref _usage, value);
    }

    /// <summary>
    /// The measurement warning shown as a glyph after the usage, or empty.
    /// </summary>
    public string Gaps
    {
        get => _gaps;
        private set => Set(ref _gaps, value);
    }

    public string Command
    {
        get => _command;
        private set => Set(ref _command, value);
    }

    /// <summary>
    /// The holder and its running ancestors, nearest first; empty unless the row is a live
    /// running job. Read on a click, so it raises no change.
    /// </summary>
    public IReadOnlyList<HostProcess> HostChain => _hostChain;

    /// <summary>
    /// Which of the card's two texts are links.
    /// </summary>
    public JobLinks Links => JobLinks.For(_linkRow, _hostChain, _cwdOpenable, _appGone);

    public bool CommandIsLink => Links.Command;

    public bool FolderIsLink => Links.Folder;

    /// <summary>
    /// The host app's display name once the tray has looked it up, or <c>null</c>.
    /// </summary>
    public string? AppName => _appName;

    /// <summary>
    /// The command's action, for its tooltip's second line, its menu item and Narrator.
    /// </summary>
    public string ShowText => LinkText.Show(_appName);

    /// <summary>
    /// The command's description for Narrator: its action while it is a link.
    /// </summary>
    public string CommandHelp => CommandIsLink ? ShowText : "";

    /// <summary>
    /// The project name's description for Narrator: the action and the path while it is a link.
    /// </summary>
    public string ProjectHelp => FolderIsLink ? LinkText.OpenFolderHelp(_projectPath) : "";

    /// <summary>
    /// A failed link's note, shown in place of the detail line, or empty.
    /// </summary>
    public string Note => _note;

    public bool HasNote => _note.Length > 0;

    /// <summary>
    /// The job row. Bindings read its members through the properties below, which raise a change
    /// only for the members that changed.
    /// </summary>
    public JobCard Card => _card;

    public string Tile => _card.Tile;

    public bool IsQueued => _card.IsQueued;

    public string? ExePath => _card.ExePath;

    public string Chip => _card.Chip;

    public string ChipTooltip => _card.ChipTooltip;

    public bool IsBenchmark => _card.IsBenchmark;

    public bool IsAutomatic => _card.IsAutomatic;

    public string AutoChip => _card.IsAutomatic ? JobCard.AutoChip : "";

    public string AutoTooltip => _card.IsAutomatic ? JobCard.AutoTooltip : "";

    public string AutoName => _card.IsAutomatic ? JobCard.AutoName : "";

    public string Strong => _card.Strong;

    public string Detail => _card.Detail;

    public string DetailTooltip => _card.DetailTooltip;

    public bool DetailIsDanger => _card.DetailIsDanger;

    public string Time => _card.Time;

    public bool TimeIsWarning => _card.TimeIsWarning;

    public double BarFraction => _card.BarFraction;

    public EdgeBarTone BarTone => _card.BarTone;

    public CardAction Action => _card.Action;

    public string ActionName => _card.ActionName;

    public bool IsEnded => _card.IsEnded;

    public bool IsStruck => _card.IsStruck;

    public DetailIcon Icon => _card.Icon;

    public bool HasAnswers => _card.Answers is not null;

    public bool HasMore => _card.Answers?.More is not null;

    public string MoreName => _card.Answers?.More?.Name ?? "";

    public string MoreTooltip => _card.Answers?.More?.Tooltip ?? "";

    public string KeepName => _card.Answers?.Keep.Name ?? "";

    public string KeepTooltip => _card.Answers?.Keep.Tooltip ?? "";

    public string PinLabel => _card.Answers?.Pin.Label ?? "";

    public string PinName => _card.Answers?.Pin.Name ?? "";

    public string PinTooltip => _card.Answers?.Pin.Tooltip ?? "";

    public bool HasSteps => _card.Steps is not null;

    public BenchmarkStep Step => _card.Steps?.Current ?? BenchmarkStep.Drain;

    public int QuietTicks => _card.Steps?.QuietTicks ?? 0;

    public double RunFraction => _card.Steps?.RunFraction ?? 0;

    public override string Key { get; }

    public override void Update(FlyoutRow fresh)
    {
        var card = (JobCardRow)fresh;
        var links = Links;
        var projectHelp = ProjectHelp;
        ShortId = card.ShortId;
        Project = card.Project;
        ProjectPath = card.ProjectPath;
        Usage = card.Usage;
        Gaps = card.Gaps;
        Command = card.Command;
        _linkRow = card._linkRow;
        _hostChain = card._hostChain;
        _cwdOpenable = card._cwdOpenable;
        // The update after a click that found the app gone says again whether it runs.
        _appGone = false;
        RaiseLinks(links, projectHelp);
        UpdateCard(card._card);
    }

    /// <summary>
    /// Records the host app's display name, which the card keeps until it leaves.
    /// </summary>
    public void SetAppName(string? name)
    {
        if (name is null || name == _appName)
        {
            return;
        }

        _appName = name;
        Raise(nameof(AppName));
        Raise(nameof(ShowText));
        Raise(nameof(CommandHelp));
    }

    /// <summary>
    /// Shows a failed link's note in place of the detail line. After
    /// <see cref="BringOutcome.Gone"/> the command turns plain before the next update.
    /// </summary>
    /// <returns>The token that clears this note, and no later one.</returns>
    public int ShowNote(string note, bool appGone = false)
    {
        if (appGone && !_appGone)
        {
            var links = Links;
            var projectHelp = ProjectHelp;
            _appGone = true;
            RaiseLinks(links, projectHelp);
        }

        SetNote(note);
        return ++_noteToken;
    }

    /// <summary>
    /// Brings the detail line back, unless a later note replaced the one
    /// <paramref name="token"/> belongs to.
    /// </summary>
    public void ClearNote(int token)
    {
        if (token == _noteToken)
        {
            SetNote("");
        }
    }

    private void SetNote(string note)
    {
        var had = HasNote;
        if (Set(ref _note, note, nameof(Note)) && had != HasNote)
        {
            Raise(nameof(HasNote));
        }
    }

    private void RaiseLinks(JobLinks before, string projectHelpBefore)
    {
        var now = Links;
        if (now.Command != before.Command)
        {
            Raise(nameof(CommandIsLink));
            Raise(nameof(CommandHelp));
        }

        Changed(now.Folder != before.Folder, nameof(FolderIsLink));
        Changed(ProjectHelp != projectHelpBefore, nameof(ProjectHelp));
        Changed(now != before, nameof(Links));
    }

    private void UpdateCard(JobCard fresh)
    {
        var old = _card;
        if (old == fresh)
        {
            return;
        }

        _card = fresh;
        Changed(old.Tile != fresh.Tile, nameof(Tile));
        Changed(old.IsQueued != fresh.IsQueued, nameof(IsQueued));
        Changed(old.ExePath != fresh.ExePath, nameof(ExePath));
        Changed(old.Chip != fresh.Chip, nameof(Chip));
        Changed(old.ChipTooltip != fresh.ChipTooltip, nameof(ChipTooltip));
        Changed(old.IsBenchmark != fresh.IsBenchmark, nameof(IsBenchmark));
        if (old.IsAutomatic != fresh.IsAutomatic)
        {
            Changed(true, nameof(IsAutomatic));
            Changed(true, nameof(AutoChip));
            Changed(true, nameof(AutoTooltip));
            Changed(true, nameof(AutoName));
        }

        Changed(old.Strong != fresh.Strong, nameof(Strong));
        Changed(old.Detail != fresh.Detail, nameof(Detail));
        Changed(old.DetailTooltip != fresh.DetailTooltip, nameof(DetailTooltip));
        Changed(old.DetailIsDanger != fresh.DetailIsDanger, nameof(DetailIsDanger));
        Changed(old.Time != fresh.Time, nameof(Time));
        Changed(old.TimeIsWarning != fresh.TimeIsWarning, nameof(TimeIsWarning));
        Changed(old.BarFraction != fresh.BarFraction, nameof(BarFraction));
        Changed(old.BarTone != fresh.BarTone, nameof(BarTone));
        Changed(old.Action != fresh.Action, nameof(Action));
        Changed(old.ActionName != fresh.ActionName, nameof(ActionName));
        Changed(old.IsEnded != fresh.IsEnded, nameof(IsEnded));
        Changed(old.IsStruck != fresh.IsStruck, nameof(IsStruck));
        Changed(old.Icon != fresh.Icon, nameof(Icon));
        Changed(old.Answers != fresh.Answers, nameof(HasAnswers));
        Changed(old.Answers?.More != fresh.Answers?.More, nameof(HasMore));
        Changed(old.Answers?.More != fresh.Answers?.More, nameof(MoreName));
        Changed(old.Answers?.More != fresh.Answers?.More, nameof(MoreTooltip));
        Changed(old.Answers?.Keep != fresh.Answers?.Keep, nameof(KeepName));
        Changed(old.Answers?.Keep != fresh.Answers?.Keep, nameof(KeepTooltip));
        Changed(old.Answers?.Pin != fresh.Answers?.Pin, nameof(PinLabel));
        Changed(old.Answers?.Pin != fresh.Answers?.Pin, nameof(PinName));
        Changed(old.Answers?.Pin != fresh.Answers?.Pin, nameof(PinTooltip));
        Changed((old.Steps is null) != (fresh.Steps is null), nameof(HasSteps));
        Changed(old.Steps?.Current != fresh.Steps?.Current, nameof(Step));
        Changed(old.Steps?.QuietTicks != fresh.Steps?.QuietTicks, nameof(QuietTicks));
        Changed(old.Steps?.RunFraction != fresh.Steps?.RunFraction, nameof(RunFraction));
        Changed(true, nameof(Card));
    }

    private void Changed(bool changed, string name)
    {
        if (changed)
        {
            Raise(name);
        }
    }
}

public sealed class IdleRow(IdleLine line) : FlyoutRow
{
    private string _label = line.Label;
    private string _ids = line.Ids;
    private string _usage = line.Usage;

    public string Label
    {
        get => _label;
        private set => Set(ref _label, value);
    }

    public string Ids
    {
        get => _ids;
        private set => Set(ref _ids, value);
    }

    public string Usage
    {
        get => _usage;
        private set => Set(ref _usage, value);
    }

    public override string Key => "idle";

    public override void Update(FlyoutRow fresh)
    {
        var idle = (IdleRow)fresh;
        Label = idle.Label;
        Ids = idle.Ids;
        Usage = idle.Usage;
    }
}

/// <summary>
/// The No lease line, after the Idle line.
/// </summary>
public sealed class UnleasedRow(UnleasedLine line) : FlyoutRow
{
    private string _label = line.Label;
    private string _ids = line.Ids;
    private string _usage = line.Usage;
    private string _tooltip = TooltipOf(line);
    private string _accessibleName = NameOf(line);

    public string Label
    {
        get => _label;
        private set => Set(ref _label, value);
    }

    public string Ids
    {
        get => _ids;
        private set => Set(ref _ids, value);
    }

    public string Usage
    {
        get => _usage;
        private set => Set(ref _usage, value);
    }

    /// <summary>
    /// The details, one session per line.
    /// </summary>
    public string Tooltip
    {
        get => _tooltip;
        private set => Set(ref _tooltip, value);
    }

    /// <summary>
    /// <c>No lease · 2: first; second</c>, for screen readers.
    /// </summary>
    public string AccessibleName
    {
        get => _accessibleName;
        private set => Set(ref _accessibleName, value);
    }

    public override string Key => "unleased";

    public override void Update(FlyoutRow fresh)
    {
        var unleased = (UnleasedRow)fresh;
        Label = unleased.Label;
        Ids = unleased.Ids;
        Usage = unleased.Usage;
        Tooltip = unleased.Tooltip;
        AccessibleName = unleased.AccessibleName;
    }

    private static string TooltipOf(UnleasedLine line) => string.Join('\n', line.Details);

    private static string NameOf(UnleasedLine line) =>
        $"{line.Label}: {string.Join("; ", line.Details)}";
}

/// <summary>
/// The Recently finished heading and its card of rows, shown while nothing runs or waits.
/// </summary>
public sealed class RecentRow(IReadOnlyList<RecentLine> lines) : FlyoutRow
{
    /// <summary>
    /// Changed in place, like the Resources card's lists. Under Native AOT, handing XAML a new
    /// <c>List</c> through the binding failed with E_INVALIDARG in <c>ItemsSource</c>, which
    /// ended the app.
    /// </summary>
    public ObservableCollection<RecentLine> Lines { get; } = new(lines);

    public override string Key => "recent";

    public override void Update(FlyoutRow fresh)
    {
        var lines = ((RecentRow)fresh).Lines;
        if (lines.SequenceEqual(Lines))
        {
            return;
        }

        Lines.Clear();
        foreach (var line in lines)
        {
            Lines.Add(line);
        }
    }
}

/// <summary>
/// The first-run card with its Launch at logon switch and Done.
/// </summary>
public sealed class WelcomeRow(WelcomeCard card) : FlyoutRow
{
    private bool _launchAtLogon = card.LaunchAtLogon;
    private bool _notificationsOff = card.NotificationsOff;

    public bool LaunchAtLogon
    {
        get => _launchAtLogon;
        private set => Set(ref _launchAtLogon, value);
    }

    /// <summary>
    /// Windows has Allot's toasts turned off; the card says so, with a link to Settings.
    /// </summary>
    public bool NotificationsOff
    {
        get => _notificationsOff;
        private set => Set(ref _notificationsOff, value);
    }

    public override string Key => "welcome";

    public override void Update(FlyoutRow fresh)
    {
        var welcome = (WelcomeRow)fresh;
        LaunchAtLogon = welcome.LaunchAtLogon;
        NotificationsOff = welcome.NotificationsOff;
    }
}

/// <summary>
/// The "No jobs running or waiting." line.
/// </summary>
public sealed class NothingRow : FlyoutRow
{
    public override string Key => "nothing";

    public override void Update(FlyoutRow fresh)
    {
    }
}
