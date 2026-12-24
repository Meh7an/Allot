namespace Allot.Tray.Core.Links;

/// <summary>
/// How bringing a job's host app forward ended.
/// </summary>
public enum BringOutcome
{
    /// <summary>
    /// A window of the app came to the front.
    /// </summary>
    Shown,

    /// <summary>
    /// The lease holder no longer runs, so neither does the app the job ran in.
    /// </summary>
    Gone,

    /// <summary>
    /// The holder runs, but no window of its host chain can be brought forward.
    /// </summary>
    NoWindow,
}

/// <summary>
/// How opening the project folder ended.
/// </summary>
public enum FolderOutcome
{
    Opened,
    Missing,
    Failed,
}

/// <summary>
/// The words of a card's two links, its menu and its failure note, in the tray's sentence case.
/// </summary>
public static class LinkText
{
    /// <summary>
    /// The menu item and tooltip line that open the folder.
    /// </summary>
    public const string OpenFolder = "Open in File Explorer";

    public const string CopyCommand = "Copy command";

    public const string CopyFolderPath = "Copy folder path";

    /// <summary>
    /// How long a failure note replaces the card's detail line.
    /// </summary>
    public static readonly TimeSpan NoteDuration = TimeSpan.FromSeconds(4);

    /// <summary>
    /// The display name of a host app: its Start menu name, else its file description, else
    /// <c>null</c> when neither is known.
    /// </summary>
    /// <param name="startMenuName">The name the Start menu shows for the window's app ID.</param>
    /// <param name="fileDescription">The executable's file description.</param>
    public static string? AppName(string? startMenuName, string? fileDescription) =>
        !string.IsNullOrWhiteSpace(startMenuName) ? startMenuName.Trim()
            : !string.IsNullOrWhiteSpace(fileDescription) ? fileDescription.Trim()
            : null;

    /// <summary>
    /// The command's action: <c>Show Terminal</c>, or <c>Show app</c> when the name is unknown.
    /// </summary>
    public static string Show(string? app) => $"Show {app ?? "app"}";

    /// <summary>
    /// The project name's description for Narrator: the action, then the path.
    /// </summary>
    public static string OpenFolderHelp(string path) => $"{OpenFolder}, {path}";

    /// <summary>
    /// The note a failed bring-forward shows, or empty when the app came forward.
    /// </summary>
    public static string Note(BringOutcome outcome, string? app) => outcome switch
    {
        BringOutcome.Gone => $"{app ?? "The app"} is no longer running",
        BringOutcome.NoWindow => $"{app ?? "The app"} has no window to show",
        _ => "",
    };

    /// <summary>
    /// The note a failed folder open shows, or empty when the folder opened.
    /// </summary>
    /// <param name="outcome">How the open ended.</param>
    /// <param name="folderName">The project folder's name, as the strip shows it.</param>
    public static string Note(FolderOutcome outcome, string folderName) => outcome switch
    {
        FolderOutcome.Missing => $"The folder {folderName} no longer exists",
        FolderOutcome.Failed => $"Couldn't open {folderName}",
        _ => "",
    };
}
