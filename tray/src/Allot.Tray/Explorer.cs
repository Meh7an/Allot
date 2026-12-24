using System.ComponentModel;
using System.Diagnostics;

namespace Allot.Tray;

/// <summary>
/// Opens folders in File Explorer: the log folder and a job card's project folder.
/// </summary>
internal static class Explorer
{
    /// <returns>True when Explorer started; a failure is logged.</returns>
    public static bool Open(string directory)
    {
        try
        {
            using var explorer = Process.Start(
                new ProcessStartInfo("explorer.exe") { ArgumentList = { directory } });
            return true;
        }
        catch (Exception error) when (error is Win32Exception or InvalidOperationException)
        {
            AppLog.Write($"opening {directory} failed: {error.Message}");
            return false;
        }
    }
}
