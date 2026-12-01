import AllotContract
import Foundation

/// A press of Check now that allotd has not answered, or why it refused.
public struct UpdateCheckPress: Sendable, Equatable {
    public var pending = false
    public var problem: String?

    public init(pending: Bool = false, problem: String? = nil) {
        self.pending = pending
        self.problem = problem
    }
}

/// What the panel's update banner and Settings › Service say about a newer app, and offer. The
/// Windows tray app's `UpdateView`, except that a release counts as newer against the app's own
/// version rather than the service's, so an app behind its service is still offered one.
public struct AppUpdateView: Sendable, Equatable {
    public static let updating = "Updating…"

    /// Nothing to show.
    public static let hidden = AppUpdateView()

    /// The state in a line, or empty while there is nothing to show.
    public private(set) var title = ""

    /// Why a check, an update or a press failed, or empty.
    public private(set) var detail = ""

    /// What the update that ran had to say, for Settings.
    public private(set) var notes = ""

    /// When the last check finished, or empty; Settings only.
    public private(set) var checked = ""

    /// The Update button's title, or empty without the button.
    public private(set) var updateButton = ""

    public private(set) var canUpdate = false

    /// The Check now button's title, or empty without the button.
    public private(set) var checkButton = ""

    public private(set) var canCheck = false

    /// The panel shows a banner too: a release is out, installing or not installed.
    public private(set) var inPanel = false

    /// The last update did not finish.
    public private(set) var failed = false

    /// The release Update installs.
    public private(set) var version: ServiceVersion?

    /// What to do by hand after macOS refused the swap.
    public private(set) var handOver: HandOver?

    /// - Parameters:
    ///   - status: The service status of the latest poll; only a running service knows of
    ///     releases.
    ///   - update: What allotd says, or `nil` from one that does not check.
    ///   - appVersion: The running app's version, or `nil` for a build without one.
    ///   - run: The app's own update under way or not finished, which shows whatever allotd
    ///     says.
    ///   - press: What a press of Check now is doing.
    ///   - now: The moment, to tell a check of today from an older one.
    ///   - timeZone: The time zone the check's time is shown in.
    ///   - locale: The locale that formats the check's time.
    public static func from(
        status: ServiceStatus,
        update: UpdateStatus?,
        appVersion: ServiceVersion?,
        run: AppUpdateRun?,
        press: UpdateCheckPress = UpdateCheckPress(),
        now: Date = Date(),
        timeZone: TimeZone = .current,
        locale: Locale = .current
    ) -> AppUpdateView {
        let served = status == .running ? update : nil
        var view = AppUpdateView()
        if let served, let appVersion {
            view.describe(served, appVersion, press)
            view.checked = lastChecked(
                served.checkedAtMs, now: now, timeZone: timeZone, locale: locale)
        }
        // A run for a release that has since been passed gives way to the newer offer.
        if let run, view.version.map({ $0 <= run.version }) ?? true {
            view.show(run)
        }
        return view
    }

    private mutating func describe(
        _ update: UpdateStatus,
        _ appVersion: ServiceVersion,
        _ press: UpdateCheckPress
    ) {
        if update.state == .disabled {
            title = "Update checks are off"
            return
        }
        if appVersion.description != update.installed {
            notes = update.notes.joined(separator: "\n")
        }
        let latest = update.latest.flatMap { ServiceVersion($0) }
        let newer = latest.map { $0 > appVersion } ?? false
        if update.state == .installing {
            title = "Updating to \(update.latest ?? "the latest release")…"
            updateButton = Self.updating
            inPanel = newer
            return
        }

        let checking = press.pending || update.state == .checking
        checkButton = checking ? "Checking…" : "Check now"
        canCheck = !checking
        if let latest, newer {
            version = latest
            inPanel = true
            canUpdate = !checking
            if update.state == .installFailed {
                title = "The update to \(latest) did not finish"
                detail = SettingsBanners.sentence(update.reason)
                updateButton = "Try again"
                failed = true
            } else {
                title = "Allot \(latest) is available"
                updateButton = "Update"
            }
        } else {
            switch update.state {
            case .checking:
                title = "Checking for updates…"
            case .checkFailed:
                title = "Could not check for updates"
                detail = SettingsBanners.sentence(update.reason)
            case .unchecked:
                title = "Not checked for updates yet"
            default:
                title = "Allot \(appVersion) is up to date"
            }
        }
        if let problem = press.problem {
            detail = SettingsBanners.sentence(problem)
        }
    }

    private mutating func show(_ run: AppUpdateRun) {
        inPanel = true
        version = run.version
        switch run.phase {
        case .updating:
            title = "Updating to \(run.version)…"
            detail = ""
            updateButton = Self.updating
            canUpdate = false
            checkButton = ""
            canCheck = false
            failed = false
        case .failed(let reason):
            title = "The update to \(run.version) did not finish"
            detail = SettingsBanners.sentence(reason)
            updateButton = "Try again"
            canUpdate = true
            failed = true
        case .handedOver(let handOver):
            title = "Install Allot \(run.version) by hand"
            detail = SettingsBanners.sentence(handOver.reason)
                + " Quit Allot, then drag the new app into Applications."
            updateButton = "Try again"
            canUpdate = true
            failed = true
            self.handOver = handOver
        }
    }

    private static func lastChecked(
        _ checkedAtMs: Int64?,
        now: Date,
        timeZone: TimeZone,
        locale: Locale
    ) -> String {
        guard let checkedAtMs else {
            return ""
        }
        let then = Date(timeIntervalSince1970: Double(checkedAtMs) / 1000)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let today = calendar.isDate(then, inSameDayAs: now)
        var style = Date.FormatStyle(date: today ? .omitted : .numeric, time: .shortened)
        style.timeZone = timeZone
        style.locale = locale
        return "Last checked \(then.formatted(style))"
    }
}
