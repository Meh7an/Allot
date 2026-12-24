using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.Links;

/// <summary>
/// Why a top-level window cannot be brought forward.
/// </summary>
[Flags]
public enum WindowTraits
{
    None = 0,

    /// <summary>
    /// Not <c>WS_VISIBLE</c>.
    /// </summary>
    Hidden = 1,

    /// <summary>
    /// Has an owner window, so it is a dialog or palette of another window.
    /// </summary>
    Owned = 2,

    /// <summary>
    /// <c>WS_EX_TOOLWINDOW</c>.
    /// </summary>
    Tool = 4,

    /// <summary>
    /// <c>WS_EX_NOACTIVATE</c>: the Claude desktop app's click-through overlay is one.
    /// </summary>
    NoActivate = 8,

    /// <summary>
    /// Cloaked by its own app (<c>DWMWA_CLOAKED</c> value 1). A window on another virtual
    /// desktop is cloaked by the shell instead and stays eligible.
    /// </summary>
    Cloaked = 16,
}

/// <summary>
/// A top-level window as the tray lists it.
/// </summary>
/// <param name="Pid">The process that owns the window.</param>
/// <param name="Title">The window's title.</param>
/// <param name="Traits">Why it cannot be brought forward; none for an eligible window.</param>
public sealed record HostWindow(
    uint Pid, string Title, WindowTraits Traits = WindowTraits.None);

/// <summary>
/// The window a job's command line brings forward when the console owner gives none: the
/// nearest process of the host chain that owns an eligible window, then among its windows the
/// first whose title names the project folder, else the most recent.
/// </summary>
public static class WindowPick
{
    // The shell's own windows (the desktop, File Explorer) sit above every app in the chain.
    private const string Shell = "explorer.exe";

    // A folder name hits only when it stands alone in the title: between these characters,
    // whitespace or the title's ends. So "api" does not hit "rapid-notes".
    private const string Boundaries = "/\\:-—·|()[]@~";

    /// <summary>
    /// The index in <paramref name="windows"/> to bring forward, or <c>null</c> for none.
    /// </summary>
    /// <param name="chain">The job's host chain, nearest first.</param>
    /// <param name="windows">Every top-level window, most recent first.</param>
    /// <param name="folder">The project folder's path, or <c>null</c>.</param>
    public static int? Pick(
        IReadOnlyList<HostProcess> chain, IReadOnlyList<HostWindow> windows, string? folder)
    {
        var name = FolderName(folder);
        foreach (var process in chain)
        {
            if (string.Equals(process.Name, Shell, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }
            var owned = Enumerable.Range(0, windows.Count)
                .Where(i => windows[i].Pid == process.Pid
                    && windows[i].Traits == WindowTraits.None)
                .ToList();
            if (owned.Count == 0)
            {
                continue;
            }
            foreach (var index in owned)
            {
                if (TitleNames(windows[index].Title, name))
                {
                    return index;
                }
            }
            return owned[0];
        }
        return null;
    }

    /// <summary>
    /// The last segment of a path, split at either slash, or empty.
    /// </summary>
    public static string FolderName(string? path)
    {
        var trimmed = (path ?? "").TrimEnd('/', '\\');
        return trimmed[(trimmed.LastIndexOfAny(['/', '\\']) + 1)..];
    }

    /// <summary>
    /// Whether a window title names the folder as a whole segment, ignoring case.
    /// </summary>
    public static bool TitleNames(string title, string folderName)
    {
        if (folderName.Length == 0)
        {
            return false;
        }
        var text = title.ToLowerInvariant();
        var name = folderName.ToLowerInvariant();
        for (var at = text.IndexOf(name, StringComparison.Ordinal);
            at >= 0;
            at = text.IndexOf(name, at + 1, StringComparison.Ordinal))
        {
            var end = at + name.Length;
            if ((at == 0 || IsBoundary(text[at - 1]))
                && (end == text.Length || IsBoundary(text[end])))
            {
                return true;
            }
        }
        return false;
    }

    private static bool IsBoundary(char c) => char.IsWhiteSpace(c) || Boundaries.Contains(c);
}
