using System.Diagnostics;
using System.Runtime.InteropServices;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Links;
using Allot.Tray.Interop;

namespace Allot.Tray.Links;

/// <summary>
/// Finds the window a job runs in and brings it to the front. Only the process that got the
/// click may take the foreground, so this runs on the UI thread inside the click handler.
/// </summary>
internal static class HostApps
{
    // FILETIME ticks of the Unix epoch, and per second.
    private const long UnixEpochTicks = 116_444_736_000_000_000;
    private const long TicksPerSecond = 10_000_000;

    // allotd and this tray round the start time each their own way.
    private const ulong StartTimeSlackSecs = 1;

    // System.AppUserModel.ID is property 5 of this format.
    private const uint AppUserModelIdProperty = 5;

    private static readonly Guid AppUserModelIdFormat =
        new("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3");

    private static readonly Guid AppsFolder = new("1E87508D-89C2-42F0-8A7E-645A0F50CA58");

    private static readonly Guid PropertyStoreIid =
        new("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99");

    private static readonly Guid ShellItemIid = new("43826D1E-E718-42EE-BC55-A1E261C37BFE");

    /// <summary>
    /// Brings the job's host window forward, restoring it if it is minimized.
    /// </summary>
    /// <param name="chain">The holder and its running ancestors, nearest first.</param>
    /// <param name="folder">The project folder, whose name picks among an app's windows.</param>
    /// <returns>How it ended, and the app's display name when a window was found.</returns>
    public static (BringOutcome Outcome, string? AppName) Bring(
        IReadOnlyList<HostProcess> chain,
        string folder)
    {
        var (window, missing) = Find(chain, folder);
        if (window == 0)
        {
            return (missing, null);
        }

        var name = AppName(window);
        if (NativeMethods.IsIconic(window))
        {
            _ = NativeMethods.ShowWindowAsync(window, NativeMethods.SwRestore);
        }

        if (!NativeMethods.SetForegroundWindow(window) && !IsForeground(window))
        {
            AppLog.Write($"bringing {name ?? "the host app"} forward was refused");
            return (BringOutcome.NoWindow, name);
        }

        return (BringOutcome.Shown, name);
    }

    /// <summary>
    /// The display name of the app that would come forward, or <c>null</c> without a window.
    /// </summary>
    public static string? NameOf(IReadOnlyList<HostProcess> chain, string folder)
    {
        var (window, _) = Find(chain, folder);
        return window == 0 ? null : AppName(window);
    }

    /// <returns>The window to bring forward, or 0 with the reason there is none.</returns>
    private static (nint Window, BringOutcome Missing) Find(
        IReadOnlyList<HostProcess> chain,
        string folder)
    {
        if (chain.Count == 0 || !IsRunning(chain[0]))
        {
            return (0, BringOutcome.Gone);
        }

        // The console owner finds the exact Terminal window, even when Terminal is no ancestor
        // of the job; the chain only knows the process, and Terminal runs every window in one.
        var console = ConsoleOwner(chain[0].Pid);
        var running = chain.Where(IsRunning).ToList();
        var pids = running.Select(process => process.Pid).ToHashSet();
        if (console != 0)
        {
            _ = NativeMethods.GetWindowThreadProcessId(console, out var consolePid);
            _ = pids.Add(consolePid);
        }

        var windows = TopWindows(pids);
        if (console != 0
            && windows.FindIndex(window => window.Handle == console) is >= 0 and var at
            && windows[at].Window.Traits == WindowTraits.None)
        {
            return (console, BringOutcome.Shown);
        }

        var candidates = windows.Select(window => window.Window).ToList();
        var pick = WindowPick.Pick(running, candidates, folder);
        return pick is { } index
            ? (windows[index].Handle, BringOutcome.Shown)
            : (0, BringOutcome.NoWindow);
    }

    /// <summary>
    /// Whether the process still runs with the start time allotd saw, so its PID was not reused.
    /// A process this tray may not query (elevated, protected) counts as running.
    /// </summary>
    private static bool IsRunning(HostProcess process)
    {
        var handle = NativeMethods.OpenProcess(
            NativeMethods.ProcessQueryLimitedInformation, false, process.Pid);
        if (handle == 0)
        {
            return Marshal.GetLastPInvokeError() == NativeMethods.ErrorAccessDenied;
        }

        try
        {
            if (!NativeMethods.GetExitCodeProcess(handle, out var code)
                || code != NativeMethods.StillActive)
            {
                return false;
            }

            if (!NativeMethods.GetProcessTimes(handle, out var created, out _, out _, out _))
            {
                return true;
            }

            var started = (ulong)Math.Max(0, (created - UnixEpochTicks) / TicksPerSecond);
            var apart = started > process.StartTime
                ? started - process.StartTime
                : process.StartTime - started;
            return apart <= StartTimeSlackSecs;
        }
        finally
        {
            _ = NativeMethods.CloseHandle(handle);
        }
    }

    /// <summary>
    /// The top-level window that owns the console the process runs in, or 0. The tray attaches
    /// to that console only for the three calls that read it. While attached it ignores the
    /// console's Ctrl+C and Ctrl+Break, which would otherwise end it, and it never writes there:
    /// nothing in the tray uses the console, and its standard handles are put back afterwards.
    /// </summary>
    private static unsafe nint ConsoleOwner(uint pid)
    {
        var input = NativeMethods.GetStdHandle(NativeMethods.StdInputHandle);
        var output = NativeMethods.GetStdHandle(NativeMethods.StdOutputHandle);
        var error = NativeMethods.GetStdHandle(NativeMethods.StdErrorHandle);
        _ = NativeMethods.SetConsoleCtrlHandler(&IgnoreConsoleSignal, true);
        try
        {
            _ = NativeMethods.FreeConsole();
            if (!NativeMethods.AttachConsole(pid))
            {
                return 0;
            }

            try
            {
                var console = NativeMethods.GetConsoleWindow();
                return console == 0
                    ? 0
                    : NativeMethods.GetAncestor(console, NativeMethods.GaRootOwner);
            }
            finally
            {
                _ = NativeMethods.FreeConsole();
            }
        }
        finally
        {
            _ = NativeMethods.SetStdHandle(NativeMethods.StdInputHandle, input);
            _ = NativeMethods.SetStdHandle(NativeMethods.StdOutputHandle, output);
            _ = NativeMethods.SetStdHandle(NativeMethods.StdErrorHandle, error);
            _ = NativeMethods.SetConsoleCtrlHandler(&IgnoreConsoleSignal, false);
        }
    }

    [UnmanagedCallersOnly]
    private static int IgnoreConsoleSignal(uint _) => 1;

    /// <summary>
    /// The top-level windows of these processes, most recent first, with what keeps each from
    /// coming forward.
    /// </summary>
    private static unsafe List<(nint Handle, HostWindow Window)> TopWindows(HashSet<uint> pids)
    {
        var handles = new List<nint>();
        var state = GCHandle.Alloc(handles);
        try
        {
            _ = NativeMethods.EnumWindows(&CollectWindow, GCHandle.ToIntPtr(state));
        }
        finally
        {
            state.Free();
        }

        var windows = new List<(nint, HostWindow)>();
        foreach (var handle in handles)
        {
            _ = NativeMethods.GetWindowThreadProcessId(handle, out var pid);
            if (pids.Contains(pid))
            {
                var traits = TraitsOf(handle);
                var title = traits == WindowTraits.None ? TitleOf(handle) : "";
                windows.Add((handle, new HostWindow(pid, title, traits)));
            }
        }

        return windows;
    }

    [UnmanagedCallersOnly]
    private static int CollectWindow(nint handle, nint state)
    {
        if (GCHandle.FromIntPtr(state).Target is List<nint> handles)
        {
            handles.Add(handle);
        }

        return 1;
    }

    private static WindowTraits TraitsOf(nint handle)
    {
        var traits = WindowTraits.None;
        if (!NativeMethods.IsWindowVisible(handle))
        {
            traits |= WindowTraits.Hidden;
        }

        if (NativeMethods.GetWindow(handle, NativeMethods.GwOwner) != 0)
        {
            traits |= WindowTraits.Owned;
        }

        var style = (long)NativeMethods.GetWindowLongPtr(handle, NativeMethods.GwlExStyle);
        // WS_EX_APPWINDOW puts a tool window on the taskbar after all.
        if ((style & NativeMethods.WsExToolWindow) != 0
            && (style & NativeMethods.WsExAppWindow) == 0)
        {
            traits |= WindowTraits.Tool;
        }

        if ((style & NativeMethods.WsExNoActivate) != 0)
        {
            traits |= WindowTraits.NoActivate;
        }

        if (NativeMethods.DwmGetWindowAttributeInt(
                handle, NativeMethods.DwmwaCloaked, out var cloaked, sizeof(int)) == 0
            && cloaked == 1)
        {
            traits |= WindowTraits.Cloaked;
        }

        return traits;
    }

    private static unsafe string TitleOf(nint handle)
    {
        const int max = 512;
        var text = stackalloc char[max];
        var length = NativeMethods.GetWindowText(handle, text, max);
        return length > 0 ? new string(text, 0, length) : "";
    }

    private static bool IsForeground(nint window)
    {
        var foreground = NativeMethods.GetForegroundWindow();
        return foreground == window
            || NativeMethods.GetAncestor(foreground, NativeMethods.GaRootOwner) == window;
    }

    /// <summary>
    /// The Start menu name of the window's app ID ("Terminal", "Claude"), else the executable's
    /// file description, else <c>null</c>. Windows Terminal's file description is "Windows
    /// Terminal Host", so the app ID comes first.
    /// </summary>
    private static string? AppName(nint window)
    {
        _ = NativeMethods.GetWindowThreadProcessId(window, out var pid);
        var appId = WindowAppId(window) ?? ProcessAppId(pid);
        var startMenu = appId is null ? null : StartMenuName(appId);
        if (startMenu is not null)
        {
            return LinkText.AppName(startMenu, null);
        }

        string? description = null;
        if (ImagePath(pid) is { } exe)
        {
            try
            {
                description = FileVersionInfo.GetVersionInfo(exe).FileDescription;
            }
            catch (FileNotFoundException)
            {
                // The executable went away since its window was listed: no name, "Show app".
            }
        }

        return LinkText.AppName(null, description);
    }

    // A packaged app's ID, such as Microsoft.WindowsTerminal_8wekyb3d8bbwe!App.
    private static unsafe string? ProcessAppId(uint pid)
    {
        var handle = NativeMethods.OpenProcess(
            NativeMethods.ProcessQueryLimitedInformation, false, pid);
        if (handle == 0)
        {
            return null;
        }

        try
        {
            var length = (uint)NativeMethods.AppUserModelIdMaxLength;
            var id = stackalloc char[NativeMethods.AppUserModelIdMaxLength];
            return NativeMethods.GetApplicationUserModelId(handle, ref length, id) == 0
                && length > 1
                    ? new string(id, 0, (int)length - 1)
                    : null;
        }
        finally
        {
            _ = NativeMethods.CloseHandle(handle);
        }
    }

    // The ID an unpackaged app gives its window, read through the window's property store with
    // raw vtable calls, which Native AOT allows where built-in COM interop is not.
    private static unsafe string? WindowAppId(nint window)
    {
        if (NativeMethods.SHGetPropertyStoreForWindow(window, PropertyStoreIid, out var store) != 0
            || store == 0)
        {
            return null;
        }

        try
        {
            var key = new NativeMethods.PropertyKey
            {
                FormatId = AppUserModelIdFormat,
                PropertyId = AppUserModelIdProperty,
            };
            var value = default(NativeMethods.PropVariant);
            // IPropertyStore::GetValue is slot 5.
            var getValue = (delegate* unmanaged<nint, NativeMethods.PropertyKey*,
                NativeMethods.PropVariant*, int>)VtableSlot(store, 5);
            if (getValue(store, &key, &value) != 0)
            {
                return null;
            }

            var id = value.Type == NativeMethods.VtLpwstr
                ? Marshal.PtrToStringUni(value.Pointer)
                : null;
            _ = NativeMethods.PropVariantClear(ref value);
            return string.IsNullOrEmpty(id) ? null : id;
        }
        finally
        {
            _ = Marshal.Release(store);
        }
    }

    private static unsafe string? StartMenuName(string appId)
    {
        if (NativeMethods.SHCreateItemInKnownFolder(
                AppsFolder, 0, appId, ShellItemIid, out var item) != 0
            || item == 0)
        {
            return null;
        }

        try
        {
            // IShellItem::GetDisplayName is slot 5.
            var getDisplayName = (delegate* unmanaged<nint, int, nint*, int>)VtableSlot(item, 5);
            nint name;
            if (getDisplayName(item, NativeMethods.SigdnNormalDisplay, &name) != 0 || name == 0)
            {
                return null;
            }

            var text = Marshal.PtrToStringUni(name);
            Marshal.FreeCoTaskMem(name);
            return text;
        }
        finally
        {
            _ = Marshal.Release(item);
        }
    }

    private static unsafe void* VtableSlot(nint instance, int slot) =>
        (*(void***)instance)[slot];

    private static unsafe string? ImagePath(uint pid)
    {
        var handle = NativeMethods.OpenProcess(
            NativeMethods.ProcessQueryLimitedInformation, false, pid);
        if (handle == 0)
        {
            return null;
        }

        try
        {
            const int max = 1024;
            var path = stackalloc char[max];
            var size = (uint)max;
            return NativeMethods.QueryFullProcessImageName(handle, 0, path, ref size)
                ? new string(path, 0, (int)size)
                : null;
        }
        finally
        {
            _ = NativeMethods.CloseHandle(handle);
        }
    }
}
