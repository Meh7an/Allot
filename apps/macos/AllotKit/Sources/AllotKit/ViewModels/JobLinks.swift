import AllotContract
import Foundation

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

/// What the panel itself knows about its cards' links, by lease, beyond allotd's state.
public struct LinkState: Sendable, Equatable {
    /// The host app's display name, for the cards whose app was found.
    public var appNames: [Int64: String] = [:]

    /// The last click found the app gone; the command stays plain until the next poll.
    public var appGone: Set<Int64> = []

    /// The failure notes still showing.
    public var notes: [Int64: String] = [:]

    public init() {}
}

/// How bringing a job's host app forward ended.
public enum BringOutcome: Sendable, Equatable {
    /// The app came to the front.
    case shown

    /// The lease holder no longer runs, so neither does the app the job ran in.
    case gone

    /// The holder runs, but no app of its host chain can be brought forward.
    case noWindow
}

/// How opening the project folder ended.
public enum FolderOutcome: Sendable, Equatable {
    case opened
    case missing
    case failed
}

/// Brings a job's host app forward and opens its folder; the app supplies it, the tests fake it.
@MainActor
public protocol JobLinker: AnyObject {
    /// The display name of the app the chain's command would bring forward, or `nil`.
    func appName(chain: [HostProcess]) -> String?

    func bring(chain: [HostProcess]) async -> BringOutcome

    func openFolder(_ path: String) -> FolderOutcome
}

/// The words of a card's two links, its menu and its failure note, in the macOS title case.
public enum LinkText {
    /// The menu item and tooltip line that open the folder.
    public static let openFolder = "Open in Finder"

    public static let copyCommand = "Copy Command"

    public static let copyFolderPath = "Copy Folder Path"

    /// How long a failure note replaces the card's detail line.
    public static let noteDuration = Duration.seconds(4)

    /// The command's action: `Show Terminal`, or `Show App` when the name is unknown.
    public static func show(_ app: String?) -> String {
        "Show \(app ?? "App")"
    }

    /// The project name's hint for VoiceOver: the action, then the path with `~` for home.
    public static func openFolderHint(_ path: String, home: String = NSHomeDirectory()) -> String {
        "\(openFolder), \(abbreviated(path, home: home))"
    }

    /// The note a failed bring-forward shows, or empty when the app came forward.
    public static func note(_ outcome: BringOutcome, app: String?) -> String {
        switch outcome {
        case .shown: ""
        case .gone: "\(app ?? "The app") is no longer running"
        case .noWindow: "\(app ?? "The app") has no window to show"
        }
    }

    /// The note a failed folder open shows, or empty when the folder opened.
    ///
    /// - Parameter folderName: The project folder's name, as the strip shows it.
    public static func note(_ outcome: FolderOutcome, folderName: String) -> String {
        switch outcome {
        case .opened: ""
        case .missing: "The folder \(folderName) no longer exists"
        case .failed: "Couldn't open \(folderName)"
        }
    }

    private static func abbreviated(_ path: String, home: String) -> String {
        let home = home.hasSuffix("/") ? String(home.dropLast()) : home
        guard !home.isEmpty else {
            return path
        }
        if path == home {
            return "~"
        }
        return path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
    }
}
