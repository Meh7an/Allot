import Darwin

/// One running process as the kernel lists it.
struct RunningProcess: Sendable, Equatable {
    let pid: Int32
    let parent: Int32

    /// Seconds since the Unix epoch, as allotd's `start_time`.
    let startTime: UInt64

    let name: String
}

enum Processes {
    /// The process `pid`, or `nil` when none runs with it.
    static func info(_ pid: Int32) -> RunningProcess? {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid]
        guard sysctl(&mib, 4, &info, &size, nil, 0) == 0, size > 0, info.kp_proc.p_pid == pid
        else {
            return nil
        }
        let name = withUnsafePointer(to: &info.kp_proc.p_comm) {
            $0.withMemoryRebound(to: CChar.self, capacity: Int(MAXCOMLEN) + 1) {
                String(cString: $0)
            }
        }
        return RunningProcess(
            pid: pid, parent: info.kp_eproc.e_ppid,
            startTime: UInt64(max(0, info.kp_proc.p_un.__p_starttime.tv_sec)), name: name)
    }

    /// Whether `pid` still runs as the process that started at `startTime`: a reused PID
    /// started later. allotd and the kernel may round the second apart, so one second is
    /// allowed.
    static func isRunning(pid: UInt32, startTime: UInt64) -> Bool {
        guard let info = info(Int32(bitPattern: pid)) else {
            return false
        }
        return max(info.startTime, startTime) - min(info.startTime, startTime) <= 1
    }

    /// The executable's full path, or `nil` when it cannot be read.
    static func path(_ pid: Int32) -> String? {
        var buffer = [CChar](repeating: 0, count: 4 * Int(MAXPATHLEN))
        guard proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 else {
            return nil
        }
        let bytes = buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
        return String(decoding: bytes, as: UTF8.self)
    }
}
