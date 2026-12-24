import AllotContract

/// The kind of row a card shows, which decides whether its command can bring an app forward.
public enum LinkRow: Sendable, Equatable {
    case active
    case queued
    /// A recent or finished run: it has a folder but no holder.
    case recent
}

/// Which of a card's two texts are links. A text that is not a link reads as plain text and its
/// menu item is greyed out.
public struct JobLinks: Sendable, Equatable {
    /// The command line brings the host app forward.
    public let command: Bool

    /// The project name opens the folder.
    public let folder: Bool

    public init(command: Bool, folder: Bool) {
        self.command = command
        self.folder = folder
    }

    /// The link states of one card. The command is a link only for an active job whose host
    /// chain is not empty, since allotd empties it once the holder stops running.
    ///
    /// - Parameters:
    ///   - cwdOpenable: The `cwd_openable` flag of the session or recent run.
    ///   - appGone: The last click found the app gone, so the command turns plain before the
    ///     next update.
    public static func of(
        _ row: LinkRow, hostChain: [HostProcess], cwdOpenable: Bool, appGone: Bool
    ) -> JobLinks {
        JobLinks(
            command: row == .active && !hostChain.isEmpty && !appGone, folder: cwdOpenable)
    }
}

/// A running application as `NSRunningApplication` describes it.
public struct HostAppCandidate: Sendable, Equatable {
    public let pid: UInt32

    /// Its activation policy is `.regular`: it has a Dock icon and windows of its own.
    public let regular: Bool

    /// It has a bundle URL that `NSWorkspace.openApplication(at:)` can open.
    public let bundle: Bool

    public init(pid: UInt32, regular: Bool, bundle: Bool) {
        self.pid = pid
        self.regular = regular
        self.bundle = bundle
    }
}

/// The app a job's command line brings forward. macOS raises the app, not a window: window
/// titles can't be read without Screen Recording, so there is no window or title step.
public enum HostApp {
    /// The PID of the nearest process of the host chain that is a regular app with a bundle,
    /// or `nil` when none is. Shells, `login`, helpers such as `Code Helper` and `iTermServer`,
    /// and Claude Code's own `claude` are passed over.
    ///
    /// - Parameters:
    ///   - chain: The job's host chain, nearest first.
    ///   - apps: The running applications.
    public static func pick(chain: [HostProcess], apps: [HostAppCandidate]) -> UInt32? {
        let raisable = Set(apps.filter { $0.regular && $0.bundle }.map(\.pid))
        return chain.first { raisable.contains($0.pid) }?.pid
    }
}
