using Allot.Tray.Core.Links;

namespace Allot.Tray.Links;

/// <summary>
/// Opens a job card's project folder in File Explorer.
/// </summary>
internal static class ProjectFolder
{
    /// <summary>
    /// Opens the folder, or says why it could not. A folder that went away since the session
    /// started is told apart from one Explorer could not open.
    /// </summary>
    public static FolderOutcome Open(string path)
    {
        if (!Directory.Exists(path))
        {
            return FolderOutcome.Missing;
        }

        return Explorer.Open(path) ? FolderOutcome.Opened : FolderOutcome.Failed;
    }
}
