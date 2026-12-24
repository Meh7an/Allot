#if DEBUG
using System.Runtime.InteropServices;

using Allot.Tray.Core.Contract;
using Allot.Tray.Interop;

namespace Allot.Tray;

/// <summary>
/// For <c>--beside</c> against an allotd that predates host chains: fills what such a build
/// leaves out, so the job links can be tried on live jobs. Each active job without a host chain
/// gets its holder and the holder's running ancestors, nearest first, at most 16; a session or
/// recent run gets <c>cwd_openable</c> when its cwd is neither empty nor clipped. A state that
/// already carries chains is left as it is.
/// </summary>
internal static partial class BesideShim
{
    // allotd's chain cap, and its clip mark: MAX_CWD_CHARS characters ending in an ellipsis.
    private const int ChainCap = 16;
    private const int MaxCwdChars = 4096;

    private const uint SnapshotProcesses = 0x2;
    private const long UnixEpochTicks = 116_444_736_000_000_000;
    private const long TicksPerSecond = 10_000_000;

    public static void Fill(UiState? state)
    {
        if (state is null)
        {
            return;
        }

        var missing = state.Active.Where(job => job.HostChain.Count == 0).ToList();
        if (missing.Count > 0)
        {
            var parents = Processes();
            foreach (var job in missing)
            {
                job.HostChain = Chain(job.Lease.Holder, parents);
            }
        }

        foreach (var session in state.Sessions)
        {
            session.CwdOpenable |= Openable(session.Cwd);
        }

        foreach (var run in state.Recent)
        {
            run.CwdOpenable |= Openable(run.Cwd);
        }
    }

    private static bool Openable(string? cwd) =>
        !string.IsNullOrEmpty(cwd) && !(cwd.Length == MaxCwdChars && cwd.EndsWith('…'));

    private static List<HostProcess> Chain(
        Holder holder,
        Dictionary<uint, (uint Parent, string Name)> processes)
    {
        var chain = new List<HostProcess>();
        if (StartTime(holder.Pid) is not { } started
            || Math.Abs((long)started - (long)holder.PidStartTime) > 1
            || !processes.TryGetValue(holder.Pid, out var entry))
        {
            return chain;
        }

        chain.Add(new HostProcess { Pid = holder.Pid, StartTime = started, Name = entry.Name });
        var child = started;
        var parent = entry.Parent;
        while (chain.Count < ChainCap
            && processes.TryGetValue(parent, out var next)
            && StartTime(parent) is { } parentStarted
            && parentStarted <= child)
        {
            chain.Add(new HostProcess { Pid = parent, StartTime = parentStarted, Name = next.Name });
            child = parentStarted;
            parent = next.Parent;
        }

        return chain;
    }

    private static ulong? StartTime(uint pid)
    {
        var handle = NativeMethods.OpenProcess(
            NativeMethods.ProcessQueryLimitedInformation, false, pid);
        if (handle == 0)
        {
            return null;
        }

        try
        {
            return NativeMethods.GetProcessTimes(handle, out var created, out _, out _, out _)
                ? (ulong)Math.Max(0, (created - UnixEpochTicks) / TicksPerSecond)
                : null;
        }
        finally
        {
            _ = NativeMethods.CloseHandle(handle);
        }
    }

    private static unsafe Dictionary<uint, (uint Parent, string Name)> Processes()
    {
        var processes = new Dictionary<uint, (uint, string)>();
        var snapshot = CreateToolhelp32Snapshot(SnapshotProcesses, 0);
        if (snapshot is 0 or -1)
        {
            return processes;
        }

        try
        {
            var entry = new ProcessEntry { Size = (uint)sizeof(ProcessEntry) };
            for (var more = Process32First(snapshot, ref entry);
                more;
                more = Process32Next(snapshot, ref entry))
            {
                processes[entry.ProcessId] = (entry.ParentProcessId, new string(entry.ExeFile));
            }
        }
        finally
        {
            _ = NativeMethods.CloseHandle(snapshot);
        }

        return processes;
    }

    [LibraryImport("kernel32.dll")]
    private static partial nint CreateToolhelp32Snapshot(uint flags, uint processId);

    [LibraryImport("kernel32.dll", EntryPoint = "Process32FirstW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool Process32First(nint snapshot, ref ProcessEntry entry);

    [LibraryImport("kernel32.dll", EntryPoint = "Process32NextW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool Process32Next(nint snapshot, ref ProcessEntry entry);

    /// <summary>
    /// PROCESSENTRY32W.
    /// </summary>
    [StructLayout(LayoutKind.Sequential)]
    private unsafe struct ProcessEntry
    {
        public uint Size;
        public uint Usage;
        public uint ProcessId;
        public nint DefaultHeapId;
        public uint ModuleId;
        public uint Threads;
        public uint ParentProcessId;
        public int PriorityClassBase;
        public uint Flags;
        public fixed char ExeFile[260];
    }
}
#endif
