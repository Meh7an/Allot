using System.Globalization;

using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// What one resize did to a lease's cores and RAM, as the card words it. One check can lower one
/// and raise the other, so each takes its verb from its own numbers and not from the cause.
/// </summary>
internal sealed class ResizeChange
{
    private readonly List<Part> _parts;

    private ResizeChange(List<Part> parts, bool isMeasured)
    {
        _parts = parts;
        IsMeasured = isMeasured;
    }

    /// <summary>
    /// allotd resized the lease from what it measured, not from an answer.
    /// </summary>
    public bool IsMeasured { get; }

    /// <summary>
    /// <c>Lowered</c> or <c>Raised</c>; <c>Resized</c> for an answer, or when cores and RAM went
    /// different ways.
    /// </summary>
    public string Verb =>
        IsMeasured && SameWay ? (_parts[0].Grew ? "Raised" : "Lowered") : "Resized";

    /// <summary>
    /// The card's line: <c>Lowered 8 → 3.5 cores · used ~2.6</c>,
    /// <c>Raised 2 → 4 GB · used up to 3.4</c>, or
    /// <c>Lowered 8 → 3.5 cores · raised 2 → 4 GB</c> with the use in the tooltip.
    /// </summary>
    public string Line
    {
        get
        {
            if (!IsMeasured)
            {
                return PlainLine;
            }

            if (_parts.Count == 1)
            {
                var used = _parts[0].Used;
                return $"{Verb} {_parts[0].Sizes}{(used.Length > 0 ? $" · used {used}" : "")}";
            }

            return SameWay
                ? $"{Verb} {Sizes}"
                : _parts[0].Grew
                    ? $"Raised {_parts[0].Sizes} · lowered {_parts[1].Sizes}"
                    : $"Lowered {_parts[0].Sizes} · raised {_parts[1].Sizes}";
        }
    }

    /// <summary>
    /// The line without a verb that says why: <c>Resized 8 → 3.5 cores · 2 → 4 GB</c>.
    /// </summary>
    public string PlainLine => $"Resized {Sizes}";

    /// <summary>
    /// A tooltip line with what was used, when the card's line leaves it out; otherwise empty.
    /// </summary>
    public string UsedInTooltip
    {
        get
        {
            var used = _parts.Select(part => part.UsedText).Where(text => text.Length > 0).ToList();
            return IsMeasured && _parts.Count > 1 && used.Count > 0
                ? $"\nUsed {string.Join(" and ", used)}"
                : "";
        }
    }

    private bool SameWay => _parts.All(part => part.Grew == _parts[0].Grew);

    private string Sizes => string.Join(" · ", _parts.Select(part => part.Sizes));

    public static ResizeChange Of(LeaseResize resize)
    {
        var parts = new List<Part>(2);
        if (ChangedCores(resize))
        {
            var used = resize.MeasuredCores?.ToString("0.0", CultureInfo.InvariantCulture);
            parts.Add(new Part(
                $"{Format.CoreCount(resize.FromCores)} → {Format.Cores(resize.ToCores)}",
                resize.ToCores > resize.FromCores,
                used is null ? "" : $"~{used}",
                used is null ? "" : $"about {used} cores"));
        }

        if (ChangedRam(resize) is { } ram)
        {
            // A peak, where the measured cores are a mean.
            var used = resize.MeasuredRamMb is { } peak ? Format.Gigabytes(peak) : null;
            parts.Add(new Part(
                $"{Format.Size(ram.From)} → {Format.Size(ram.To)} GB",
                ram.To > ram.From,
                used is null ? "" : $"up to {used}",
                used is null ? "" : $"up to {used} GB of RAM"));
        }

        return new ResizeChange(
            parts,
            resize.Cause is ResizeCause.MeasuredBelow or ResizeCause.MeasuredAbove);
    }

    /// <summary>
    /// What <paramref name="resize"/> changed, at its size before: <c>8 cores</c>,
    /// <c>2 GB of RAM</c>, or both.
    /// </summary>
    public static string SizeBefore(LeaseResize resize) =>
        Format.SizeText(
            ChangedCores(resize) ? resize.FromCores : null,
            ChangedRam(resize)?.From);

    // A resize that left RAM alone always changed the cores.
    private static bool ChangedCores(LeaseResize resize) =>
        resize.FromCores != resize.ToCores || ChangedRam(resize) is null;

    private static (ulong From, ulong To)? ChangedRam(LeaseResize resize) =>
        resize is { FromRamMb: { } from, ToRamMb: { } to } && from != to ? (from, to) : null;

    /// <param name="Sizes">Before and after: <c>8 → 3.5 cores</c>.</param>
    /// <param name="Grew">It was raised, not lowered.</param>
    /// <param name="Used">The measured use on the card's line, or empty.</param>
    /// <param name="UsedText">The measured use in the tooltip, or empty.</param>
    private sealed record Part(string Sizes, bool Grew, string Used, string UsedText);
}
