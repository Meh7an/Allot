namespace Allot.Tray;

/// <summary>
/// Open logs, from the tray menu, the More options menu and the service toasts.
/// </summary>
internal static class LogFolder
{
    /// <summary>
    /// Opens the folder that holds allotd's and the tray app's logs in Explorer, creating it first
    /// so a fresh install still opens somewhere useful.
    /// </summary>
    public static void Open(string directory)
    {
        try
        {
            _ = Directory.CreateDirectory(directory);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            AppLog.Write($"opening {directory} failed: {error.Message}");
            return;
        }

        _ = Explorer.Open(directory);
    }
}
