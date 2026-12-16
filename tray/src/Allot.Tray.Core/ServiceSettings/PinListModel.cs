using System.Globalization;
using System.Text.RegularExpressions;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.ViewModels;

namespace Allot.Tray.Core.ServiceSettings;

/// <summary>
/// One pinned job as the Settings window lists it: its command and project, and the editors of
/// its cores and RAM.
/// </summary>
public sealed class PinRow
{
    internal PinRow(int index, ResizePin pin, NumberModel cores, PinRamModel? ram)
    {
        Index = index;
        Job = pin.Job;
        Cores = cores;
        Ram = ram;
        var cut = pin.Job.LastIndexOf('|');
        Command = cut < 0 ? pin.Job : pin.Job[..cut];
        Project = cut < 0 ? string.Empty : Format.Project(pin.Job[(cut + 1)..]);
    }

    /// <summary>
    /// The pin's place in the list.
    /// </summary>
    public int Index { get; }

    /// <summary>
    /// The job as allotd keeps it: the command, <c>|</c>, and the working directory.
    /// </summary>
    public string Job { get; }

    /// <summary>
    /// The command, the job's text before its last <c>|</c>.
    /// </summary>
    public string Command { get; }

    /// <summary>
    /// The folder name of the job's working directory, or empty without one.
    /// </summary>
    public string Project { get; }

    /// <summary>
    /// The cores every run of the job reserves, edited like any cores number.
    /// </summary>
    public NumberModel Cores { get; }

    /// <summary>
    /// The RAM every run of the job reserves, empty while the pin holds cores only; <c>null</c>
    /// when allotd is too old to describe it.
    /// </summary>
    public PinRamModel? Ram { get; }

    /// <summary>
    /// The row's accessible name for its Remove button.
    /// </summary>
    public string RemoveName => $"Unpin {Command}";
}

/// <summary>
/// The pinned jobs, <c>resize.pins</c>: one row per pin with its cores and RAM to edit and a
/// Remove button, written whole on every change. Pins are added by answering a resize, so the
/// list has no Add, no reset and no order to change.
/// </summary>
public sealed partial class PinListModel : ValueModel<IReadOnlyList<ResizePin>>, IValueHost
{
    /// <summary>
    /// The line shown while no job is pinned.
    /// </summary>
    public const string Empty =
        "No job is pinned. Answer a resize with Pin, or run allot pins set.";

    /// <summary>
    /// The note under an empty RAM box.
    /// </summary>
    public const string CoresOnly = "Empty: pins the cores only";

    private readonly SettingSpec _coresSpec;
    private readonly SettingSpec? _ramSpec;
    private List<PinRow> _rows;

    public PinListModel(SettingSpec spec, IValueHost host, IReadOnlyList<ResizePin> value)
        : base(spec, host, value)
    {
        Control = spec.Control as SettingControl.PinList
            ?? throw new ArgumentException($"{spec.Key} is not a pin list", nameof(spec));
        _coresSpec = CoresFieldOf(Control)
            ?? throw new ArgumentException($"{spec.Key} has no cores field", nameof(spec));
        _ramSpec = NumberFieldOf(Control, "ram_mb");
        _rows = RowsOf(value);
    }

    public SettingControl.PinList Control { get; }

    /// <summary>
    /// The rows in file order. The same list stays while the pins' jobs do, so an editor keeps
    /// its focus through a refresh.
    /// </summary>
    public IReadOnlyList<PinRow> Rows => _rows;

    /// <inheritdoc/>
    protected override bool HasDefault => false;

    /// <inheritdoc/>
    protected override IReadOnlyList<ResizePin> DefaultValue => [];

    /// <summary>
    /// The cores field of a pin list's spec, or <c>null</c> when it has none that is a number.
    /// </summary>
    public static SettingSpec? CoresFieldOf(SettingControl.PinList control) =>
        NumberFieldOf(control, "cores");

    /// <summary>
    /// Names the pin, from 1, and its field for <c>resize.pins[&lt;i&gt;].&lt;field&gt;</c>.
    /// </summary>
    public override string DescribeProblem(string problemKey, string message)
    {
        var rest = problemKey[Math.Min(Key.Length, problemKey.Length)..];
        var match = PinProblemKey().Match(rest);
        if (!match.Success)
        {
            return base.DescribeProblem(problemKey, message);
        }

        var fieldKey = match.Groups[2].Value;
        var field = Control.Fields.FirstOrDefault(candidate => candidate.Key == fieldKey);
        var subject = field is null ? string.Empty : $" {field.Label}";
        var number = int.Parse(match.Groups[1].Value, CultureInfo.InvariantCulture) + 1;
        return $"Pin {number.ToString(CultureInfo.InvariantCulture)}:{subject} {message}";
    }

    /// <summary>
    /// Removes a pin at once; allotd stops pinning the job.
    /// </summary>
    public void Remove(int index)
    {
        if (index >= 0 && index < Value.Count)
        {
            Write(Pins(Value.Where((_, at) => at != index)), true);
            _rows = RowsOf(Value);
            Changed();
        }
    }

    /// <inheritdoc/>
    public override bool Take(SettingValue value)
    {
        if (value is not SettingValue.PinsValue pinsValue)
        {
            return false;
        }

        Load(pinsValue.Value);
        return true;
    }

    /// <inheritdoc/>
    protected override bool Same(IReadOnlyList<ResizePin> left, IReadOnlyList<ResizePin> right) =>
        left.Count == right.Count
        && left.Zip(right).All(pair => pair.First == pair.Second);

    /// <inheritdoc/>
    protected override void Loaded()
    {
        var pins = Value;
        var same = _rows.Count == pins.Count
            && _rows.Zip(pins).All(pair => pair.First.Job == pair.Second.Job
                && pair.First.Cores.Issue is null
                && pair.First.Cores.Value == Widen(pair.Second.Cores)
                && (pair.First.Ram is not { } ram
                    || (ram.Issue is null && ram.Value == pair.Second.RamMb)));
        if (!same)
        {
            _rows = RowsOf(pins);
            return;
        }

        foreach (var (row, pin) in _rows.Zip(pins))
        {
            row.Cores.Load(Widen(pin.Cores));
            row.Ram?.Load(pin.RamMb);
        }
    }

    bool? IValueHost.SwitchOf(string key) => null;

    double? IValueHost.NumberOf(string key) => null;

    IReadOnlyList<SizeRow>? IValueHost.RowsOf(string key) => null;

    string IValueHost.LabelOf(string key) =>
        Control.Fields.FirstOrDefault(field => field.Key == key)?.Label ?? key;

    // A row's cores or RAM were edited: a valid number writes the whole list, a bad one shows its
    // issue on the row and sends nothing.
    void IValueHost.Edited(ValueModel model, IReadOnlyList<Change> changes, bool now)
    {
        var row = _rows.FirstOrDefault(candidate =>
            ReferenceEquals(candidate.Cores, model) || ReferenceEquals(candidate.Ram, model));
        if (row is null || row.Index >= Value.Count)
        {
            return;
        }

        var saved = Value[row.Index];
        if (model.Issue is not null || Edit(saved, row, model) is not { } edited)
        {
            MarkEdited(model.Issue);
            Host.Edited(this, [], now);
        }
        else if (edited == saved)
        {
            // Back at the saved number, such as after Escape.
            if (Issue is not null)
            {
                Flag(null);
            }
        }
        else
        {
            Write(Pins(Value.Select((pin, at) => at == row.Index ? edited : pin)), now);
        }
    }

    private static SettingSpec? NumberFieldOf(SettingControl.PinList control, string key) =>
        control.Fields.FirstOrDefault(
            field => field.Key == key && field.Control is SettingControl.Number);

    // The pin with the number `model` shows, or null when it must have one and shows none.
    private static ResizePin? Edit(ResizePin pin, PinRow row, ValueModel model)
    {
        if (ReferenceEquals(model, row.Ram))
        {
            return pin with { RamMb = (ulong?)row.Ram?.Value };
        }

        return row.Cores.Value is { } cores ? pin with { Cores = (float)cores } : null;
    }

    [GeneratedRegex(@"^\[([0-9]+)\](?:\.([A-Za-z0-9_]+))?$", RegexOptions.CultureInvariant)]
    private static partial Regex PinProblemKey();

    // A float widened to a double shows noise past its seventh digit; the shortest text that reads
    // back as the same float is what the file holds.
    private static double Widen(float value) =>
        double.Parse(
            value.ToString("R", CultureInfo.InvariantCulture),
            CultureInfo.InvariantCulture);

    private static List<ResizePin> Pins(IEnumerable<ResizePin> pins) => [.. pins];

    private List<PinRow> RowsOf(IReadOnlyList<ResizePin> pins) =>
        [.. pins.Select((pin, index) => new PinRow(
            index,
            pin,
            ValueModels.NumberFor(_coresSpec, this, Widen(pin.Cores)),
            _ramSpec is null ? null : new PinRamModel(_ramSpec, this, pin.RamMb)))];

    private void Write(List<ResizePin> pins, bool now) =>
        Apply(pins, null, new Change.SetPins { Pins = pins }, now);
}
