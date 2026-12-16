using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.ViewModels;

public enum AnswerPhase
{
    /// <summary>
    /// The answer is on its way to allotd; the strip is hidden and the line reads Answering….
    /// </summary>
    Sending,

    /// <summary>
    /// allotd refused or did not answer; the line says why in red and the strip comes back.
    /// </summary>
    Failed,
}

/// <summary>
/// What this flyout is doing to one running job's resize, as its card shows it.
/// </summary>
/// <param name="Phase">Where the answer stands.</param>
/// <param name="Message">Failed: why not.</param>
public sealed record AnswerView(AnswerPhase Phase, string Message = "");

/// <summary>
/// One button of a card's answer strip.
/// </summary>
/// <param name="Answer">What a press sends.</param>
/// <param name="Label">The button's text, for example <c>Pin 8 cores · 4 GB</c>.</param>
/// <param name="Name">The accessible name, for example <c>Pin cargo.exe to 8 cores and 4 GB of
/// RAM</c>.</param>
/// <param name="Tooltip">What the answer does.</param>
public sealed record AnswerButton(ResizeAnswer Answer, string Label, string Name, string Tooltip);

/// <summary>
/// The buttons under a card's resize line: More, Keep and Pin, left to right.
/// </summary>
/// <param name="More">Grow to the asked cores and RAM; <c>null</c> when the job already holds
/// both.</param>
/// <param name="Keep">Go back to the size before allotd's resize.</param>
/// <param name="Pin">Pin the asked cores and RAM for every run of the job.</param>
public sealed record AnswerStrip(AnswerButton? More, AnswerButton Keep, AnswerButton Pin);
