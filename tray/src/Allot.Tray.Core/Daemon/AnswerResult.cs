using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.Daemon;

/// <summary>
/// What allotd answered an answer to a resize from the flyout.
/// </summary>
/// <param name="Answered">allotd took the answer, and its session will be told.</param>
/// <param name="Text">Not answered: why not, as allotd says it.</param>
/// <param name="Cores">Answered: the lease's cores after the answer.</param>
/// <param name="RamMb">Answered: the lease's RAM after the answer, in MB; 0 when it reserves
/// none.</param>
public sealed record AnswerResult(bool Answered, string Text, float Cores = 0, ulong RamMb = 0)
{
    public static AnswerResult Taken(AnswerResponse response) =>
        new(true, "", response.Lease.Profile.Cores, response.Lease.Profile.RamMb);

    public static AnswerResult Refused(string why) => new(false, why);
}
