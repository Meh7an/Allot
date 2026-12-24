using System.Runtime.InteropServices;

namespace Allot.Tray.Interop;

/// <summary>
/// The calls that find and raise a job's host window, and name its app.
/// </summary>
internal static partial class NativeMethods
{
    public const uint GwOwner = 4;
    public const uint GaRootOwner = 3;
    public const int GwlExStyle = -20;
    public const long WsExAppWindow = 0x00040000;
    public const long WsExNoActivate = 0x08000000;
    public const int SwRestore = 9;
    public const int DwmwaCloaked = 14;

    public const uint ProcessQueryLimitedInformation = 0x1000;
    public const uint StillActive = 259;
    public const int ErrorAccessDenied = 5;

    public const int StdInputHandle = -10;
    public const int StdOutputHandle = -11;
    public const int StdErrorHandle = -12;

    // APPLICATION_USER_MODEL_ID_MAX_LENGTH, with its terminating null.
    public const int AppUserModelIdMaxLength = 130;

    public const int SigdnNormalDisplay = 0;
    public const ushort VtLpwstr = 31;

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool EnumWindows(
        delegate* unmanaged<nint, nint, int> callback,
        nint state);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool IsWindowVisible(nint hwnd);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool IsIconic(nint hwnd);

    [LibraryImport("user32.dll")]
    public static partial nint GetWindow(nint hwnd, uint command);

    [LibraryImport("user32.dll")]
    public static partial nint GetAncestor(nint hwnd, uint flags);

    [LibraryImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    public static partial nint GetWindowLongPtr(nint hwnd, int index);

    [LibraryImport("user32.dll", EntryPoint = "GetWindowTextW")]
    public static unsafe partial int GetWindowText(nint hwnd, char* text, int max);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool ShowWindowAsync(nint hwnd, int command);

    [LibraryImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
    public static partial int DwmGetWindowAttributeInt(
        nint hwnd,
        int attribute,
        out int value,
        int size);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool AttachConsole(uint processId);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool FreeConsole();

    [LibraryImport("kernel32.dll")]
    public static partial nint GetConsoleWindow();

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool SetConsoleCtrlHandler(
        delegate* unmanaged<uint, int> handler,
        [MarshalAs(UnmanagedType.Bool)] bool add);

    [LibraryImport("kernel32.dll")]
    public static partial nint GetStdHandle(int which);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool SetStdHandle(int which, nint handle);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    public static partial nint OpenProcess(
        uint access,
        [MarshalAs(UnmanagedType.Bool)] bool inherit,
        uint processId);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool CloseHandle(nint handle);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool GetExitCodeProcess(nint process, out uint exitCode);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool GetProcessTimes(
        nint process,
        out long creation,
        out long exit,
        out long kernel,
        out long user);

    [LibraryImport("kernel32.dll", EntryPoint = "QueryFullProcessImageNameW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool QueryFullProcessImageName(
        nint process,
        uint flags,
        char* path,
        ref uint size);

    [LibraryImport("kernel32.dll")]
    public static unsafe partial int GetApplicationUserModelId(
        nint process,
        ref uint length,
        char* id);

    [LibraryImport("shell32.dll")]
    public static partial int SHGetPropertyStoreForWindow(nint hwnd, in Guid iid, out nint store);

    [LibraryImport(
        "shell32.dll",
        StringMarshalling = StringMarshalling.Utf16)]
    public static partial int SHCreateItemInKnownFolder(
        in Guid folder,
        uint flags,
        string item,
        in Guid iid,
        out nint shellItem);

    [LibraryImport("ole32.dll")]
    public static partial int PropVariantClear(ref PropVariant value);

    /// <summary>
    /// PROPERTYKEY.
    /// </summary>
    [StructLayout(LayoutKind.Sequential)]
    public struct PropertyKey
    {
        public Guid FormatId;
        public uint PropertyId;
    }

    /// <summary>
    /// PROPVARIANT: its type, three reserved words, and a 16-byte union on x64.
    /// </summary>
    [StructLayout(LayoutKind.Sequential)]
    public struct PropVariant
    {
        public ushort Type;
        public ushort Reserved1;
        public ushort Reserved2;
        public ushort Reserved3;
        public nint Pointer;
        public nint Pointer2;
    }
}
