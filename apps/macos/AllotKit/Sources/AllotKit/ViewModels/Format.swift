import AllotContract
import Foundation

/// Text shared by several view models. Numbers never follow the user's locale: the UI is
/// English, and a decimal comma would read as a list separator next to the handoff's middle dots.
public enum Format {
    private static let shortIdLength = 8
    private static let initialsLength = 2

    /// The 8-character prefix the panel shows for a session UUID.
    public static func shortId(_ session: String) -> String {
        String(session.prefix(shortIdLength))
    }

    /// The project folder: the last segment of a working directory, or empty without one.
    /// Both separators count, since a state can come from a Windows daemon.
    public static func project(_ cwd: String?) -> String {
        let segments = (cwd ?? "").split { $0 == "/" || $0 == "\\" }
        return segments.last.map(String.init) ?? ""
    }

    /// Live usage as `7.8 cores · 2.9 GB`.
    public static func usage(_ usage: ResourceUsage) -> String {
        "\(oneDecimal(Double(usage.cores))) cores · \(gigabytes(usage.ramMb)) GB"
    }

    /// Megabytes as gigabytes with one decimal, divided by 1024 as Activity Monitor does.
    public static func gigabytes(_ megabytes: UInt64) -> String {
        oneDecimal(Double(megabytes) / 1024)
    }

    /// A reservation as `8 cores · 4 GB` or `2 cores · 4 GB · GPU 80% · 4 GB VRAM`. Cores always
    /// show; RAM, GPU and VRAM only when reserved.
    public static func reservation(_ profile: JobProfile) -> String {
        reservation(profile, cores: cores(profile.cores), ram: "\(size(profile.ramMb)) GB")
    }

    /// A lease's reservation as `reservation(_:)` of its profile, with its cores as
    /// `5.6 of 8 cores` and its RAM as `2 of 4 GB` when it holds less than it asked for.
    public static func reservation(_ lease: Lease) -> String {
        reservation(
            lease.profile,
            cores: granted(lease.profile.cores, asked: lease.askedCores),
            ram: grantedRam(lease.profile.ramMb, asked: lease.askedRamMb))
    }

    /// `5.6 of 8 cores` when fewer cores were granted than asked for, otherwise `cores(_:)` of
    /// the grant. A lease from before minimums has no asked cores.
    public static func granted(_ granted: Float, asked: Float?) -> String {
        guard let asked, isShort(granted, of: asked) else {
            return cores(granted)
        }
        return "\(coreCount(granted)) of \(coreCount(asked)) cores"
    }

    /// `2 of 4 GB` when less RAM was granted than asked for, otherwise `2 GB`. A lease from
    /// before RAM could shrink has no asked RAM.
    public static func grantedRam(_ granted: UInt64, asked: UInt64?) -> String {
        guard let asked, isShort(granted, of: asked) else {
            return "\(size(granted)) GB"
        }
        return "\(size(granted)) of \(size(asked)) GB"
    }

    /// Whether `reservation(_:)` of the lease names both the asked cores and the asked RAM.
    public static func isShortOfBoth(_ lease: Lease) -> Bool {
        guard let cores = lease.askedCores, let ramMb = lease.askedRamMb else {
            return false
        }
        return isShort(lease.profile.cores, of: cores) && isShort(lease.profile.ramMb, of: ramMb)
    }

    // Sizes that read the same are no shortage worth showing.
    private static func isShort(_ granted: Float, of asked: Float) -> Bool {
        asked > granted && coreCount(asked) != coreCount(granted)
    }

    private static func isShort(_ granted: UInt64, of asked: UInt64) -> Bool {
        asked > granted && size(asked) != size(granted)
    }

    /// A size in a sentence: `8 cores and 4 GB of RAM`, or the one of them that is given; no
    /// RAM reads as none given.
    public static func sizeText(cores: Float?, ramMb: UInt64?) -> String {
        var parts: [String] = []
        if let cores {
            parts.append(Self.cores(cores))
        }
        if let ramMb, ramMb > 0 {
            parts.append("\(size(ramMb)) GB of RAM")
        }
        return parts.joined(separator: " and ")
    }

    /// Median and max of a job's runs as
    /// `median 2.1 cores · 1.2 GB · 3:10   max 3.4 cores · 2 GB · 4:52`. GPU and VRAM show only
    /// when some run used them.
    public static func stats(_ stats: RunStats) -> String {
        let gpu = stats.max.gpuPct > 0
        let vram = stats.max.vramMb > 0
        let median = used(stats.median, gpu: gpu, vram: vram)
        return "median \(median)   max \(used(stats.max, gpu: gpu, vram: vram))"
    }

    private static func used(_ profile: JobProfile, gpu: Bool, vram: Bool) -> String {
        let count = profile.cores > 0 && profile.cores < 1
            ? "\(upToTwoDecimals(Double(profile.cores))) cores"
            : cores(profile.cores)
        var parts = [count, "\(size(profile.ramMb)) GB"]
        if gpu {
            parts.append("GPU \(whole(Double(profile.gpuPct)))%")
        }
        if vram {
            parts.append("\(size(profile.vramMb)) GB VRAM")
        }
        parts.append(duration(Int64(profile.estSecs)))
        return parts.joined(separator: " · ")
    }

    private static func reservation(_ profile: JobProfile, cores: String, ram: String) -> String {
        var parts = [cores]
        if profile.ramMb > 0 {
            parts.append(ram)
        }
        if profile.gpuPct > 0 {
            parts.append("GPU \(whole(Double(profile.gpuPct)))%")
        }
        if profile.vramMb > 0 {
            parts.append("\(size(profile.vramMb)) GB VRAM")
        }
        return parts.joined(separator: " · ")
    }

    /// `1 core`, `8 cores`, `2.5 cores`.
    public static func cores(_ cores: Float) -> String {
        let number = coreCount(cores)
        return number == "1" ? "1 core" : "\(number) cores"
    }

    /// A core count without its unit: `8`, `3.5`.
    public static func coreCount(_ cores: Float) -> String {
        upToOneDecimal(Double(cores))
    }

    /// A duration as `3:06`, or `1:02:03` from one hour.
    public static func duration(_ seconds: Int64) -> String {
        let seconds = max(0, seconds)
        let hours = seconds / 3600
        let minutes = seconds / 60 % 60
        let rest = seconds % 60
        return hours > 0
            ? "\(hours):\(twoDigits(minutes)):\(twoDigits(rest))"
            : "\(seconds / 60):\(twoDigits(rest))"
    }

    /// A rough wait as `2 min` or `1 h 20 min`, rounded to whole minutes and never less than
    /// one.
    public static func minutes(_ seconds: UInt64) -> String {
        let minutes = max(1, Int64((Double(seconds) / 60).rounded(.toNearestOrAwayFromZero)))
        guard minutes >= 60 else {
            return "\(minutes) min"
        }
        let hours = minutes / 60
        let rest = minutes % 60
        return rest == 0 ? "\(hours) h" : "\(hours) h \(rest) min"
    }

    /// How long ago something ended: `just now`, `4 min ago`, `2 h ago`, `3 d ago`.
    public static func ago(_ seconds: Int64) -> String {
        switch seconds {
        case ..<60: "just now"
        case ..<3600: "\(seconds / 60) min ago"
        case ..<86_400: "\(seconds / 3600) h ago"
        default: "\(seconds / 86_400) d ago"
        }
    }

    /// The two-letter placeholder for a process tile: `cargo` gives `CA`. Paths, quotes and a
    /// Windows `.exe` suffix are ignored; empty when nothing is left.
    public static func initials(_ program: String) -> String {
        var name = Substring(program.trimmingCharacters(in: .whitespaces))
        name = name.drop { $0 == "\"" }
        while name.last == "\"" {
            name = name.dropLast()
        }
        if let separator = name.lastIndex(where: { $0 == "/" || $0 == "\\" }) {
            name = name[name.index(after: separator)...]
        }
        if name.lowercased().hasSuffix(".exe") {
            name = name.dropLast(4)
        }
        let letters = name.filter { $0.isLetter || $0.isNumber }.prefix(initialsLength)
        return String(letters).uppercased()
    }

    /// Megabytes as gigabytes, whole ones without decimals and others with one: `4`, `1.5`.
    public static func size(_ megabytes: UInt64) -> String {
        upToOneDecimal(Double(megabytes) / 1024)
    }

    /// A whole number, as `GPU 80%` and `3% CPU` print it.
    public static func whole(_ value: Double) -> String {
        String(format: "%.0f", value.rounded(.toNearestOrAwayFromZero))
    }

    /// One decimal. Halves round away from zero, as the Windows app's .NET formatting does, so
    /// both apps print the same figure for the same state.
    public static func oneDecimal(_ value: Double) -> String {
        let rounded = (value * 10).rounded(.toNearestOrAwayFromZero) / 10
        return String(format: "%.1f", rounded)
    }

    // .NET's `0.#`: one decimal, dropped when it is zero.
    private static func upToOneDecimal(_ value: Double) -> String {
        let rounded = (value * 10).rounded(.toNearestOrAwayFromZero) / 10
        return rounded == rounded.rounded()
            ? String(format: "%.0f", rounded)
            : String(format: "%.1f", rounded)
    }

    // .NET's `0.##`: up to two decimals, without trailing zeros.
    private static func upToTwoDecimals(_ value: Double) -> String {
        let rounded = (value * 100).rounded(.toNearestOrAwayFromZero) / 100
        var text = String(format: "%.2f", rounded)
        while text.hasSuffix("0") {
            text.removeLast()
        }
        if text.hasSuffix(".") {
            text.removeLast()
        }
        return text
    }

    private static func twoDigits(_ value: Int64) -> String {
        value < 10 ? "0\(value)" : "\(value)"
    }
}
