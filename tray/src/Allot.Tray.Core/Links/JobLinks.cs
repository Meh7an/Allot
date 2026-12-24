using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.Links;

/// <summary>
/// The kind of row a card shows, which decides whether its command can bring an app forward.
/// </summary>
public enum LinkRow
{
    Active,
    Queued,

    /// <summary>
    /// A recent or finished run: it has a folder but no holder.
    /// </summary>
    Recent,
}

/// <summary>
/// Which of a card's two texts are links. A text that is not a link reads as plain text and its
/// menu item is greyed out.
/// </summary>
/// <param name="Command">The command line brings the host app forward.</param>
/// <param name="Folder">The project name opens the folder.</param>
public readonly record struct JobLinks(bool Command, bool Folder)
{
    /// <summary>
    /// The link states of one card. The command is a link only for an active job whose host
    /// chain is not empty, since allotd empties it once the holder stops running.
    /// </summary>
    /// <param name="row">The kind of row the card shows.</param>
    /// <param name="hostChain">The active job's host chain; empty for other rows.</param>
    /// <param name="cwdOpenable">The <c>cwd_openable</c> flag of the session or recent run.</param>
    /// <param name="appGone">
    /// The last click found the app gone, so the command turns plain before the next update.
    /// </param>
    public static JobLinks For(
        LinkRow row, IReadOnlyList<HostProcess> hostChain, bool cwdOpenable, bool appGone) =>
        new(row == LinkRow.Active && hostChain.Count > 0 && !appGone, cwdOpenable);
}
