using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// The answer state of every running card: an answer to allotd's resize on its way, and the
/// refusal that holds until the next answer or the job's end. One answer at a time per lease; an
/// answer that goes through leaves no state, as the next poll carries the hold.
/// </summary>
public sealed class JobAnswers
{
    private readonly Dictionary<long, Pending> _answers = [];
    private UiState? _seen;

    /// <summary>
    /// The cards with an answer under way or refused.
    /// </summary>
    public IReadOnlyDictionary<long, AnswerView> Views =>
        _answers.ToDictionary(pair => pair.Key, pair => pair.Value.View);

    /// <summary>
    /// An answer to this job is on its way, so its card shows no Kill.
    /// </summary>
    public bool IsSending(long lease) =>
        _answers.TryGetValue(lease, out var answer) && answer.View.Phase == AnswerPhase.Sending;

    /// <summary>
    /// Takes a poll's live state; an answer is dropped once its job is no longer running.
    /// </summary>
    public void Observe(UiState state)
    {
        _seen = state;
        foreach (var lease in _answers.Keys.ToList())
        {
            if (!state.Active.Any(job => job.Lease.Id == lease))
            {
                _ = _answers.Remove(lease);
            }
        }
    }

    /// <summary>
    /// A press of More, Keep or Pin.
    /// </summary>
    /// <returns>True when the caller sends the answer to allotd and reports back with
    /// <see cref="Finished"/>.</returns>
    public bool Press(long lease, ResizeAnswer answer)
    {
        if (IsSending(lease)
            || _seen?.Active.FirstOrDefault(job => job.Lease.Id == lease) is not { } job)
        {
            return false;
        }

        var name = job.Process?.Name ?? job.Lease.Label;
        _answers[lease] = new Pending(answer, name, new AnswerView(AnswerPhase.Sending));
        return true;
    }

    /// <summary>
    /// allotd's reply to an answer <see cref="Press"/> sent.
    /// </summary>
    /// <returns>What Narrator says when the answer went through, for example
    /// <c>cargo.exe kept at 6 cores and 4 GB of RAM</c>; otherwise <c>null</c>, as a refusal
    /// shows on the card.</returns>
    public string? Finished(long lease, AnswerResult result)
    {
        if (!_answers.TryGetValue(lease, out var answer)
            || answer.View.Phase != AnswerPhase.Sending)
        {
            return null;
        }

        if (!result.Answered)
        {
            _answers[lease] = answer with
            {
                View = new AnswerView(AnswerPhase.Failed, result.Text),
            };
            return null;
        }

        _ = _answers.Remove(lease);
        var size = Format.SizeText(result.Cores, result.RamMb);
        return answer.Kind switch
        {
            ResizeAnswer.More => $"{answer.Name} grew to {size}",
            ResizeAnswer.Keep => $"{answer.Name} kept at {size}",
            _ => $"{answer.Name} pinned to {size}",
        };
    }

    /// <param name="Kind">What was answered.</param>
    /// <param name="Name">The job's name, for Narrator.</param>
    /// <param name="View">How the card shows it.</param>
    private sealed record Pending(ResizeAnswer Kind, string Name, AnswerView View);
}
