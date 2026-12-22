import AllotKit
import AppKit
import Observation
import SwiftUI

/// What the Settings window asks the app to do with the service and the login item.
@MainActor
struct SettingsActions {
    let startService: @MainActor () -> Void

    /// What Stop Service asks first, or `nil` while no job runs or waits.
    let stopConfirmation: @MainActor () -> String?

    /// Stops allotd with the stop record; the window has asked first. `nil` when allotd
    /// accepted, else why not.
    let stopService: @MainActor () async -> String?

    /// Stops allotd and starts it on the port `config.toml` names now; `nil` when it worked,
    /// else why not.
    let restartService: @MainActor () async -> String?

    /// Installs the service binaries the app carries; the panel model shows how it went.
    let updateService: @MainActor () -> Void

    /// Updates the app to the release the panel model offers.
    let updateApp: @MainActor () -> Void

    /// The port this panel dials, which differs from `config.toml` until allotd restarts.
    let port: @MainActor () -> UInt16

    /// Why the last Start Service failed, if it did.
    let startProblem: @MainActor () -> String?

    let openLogs: @MainActor () -> Void
    let setLaunchAtLogin: @MainActor (Bool) -> Void
    let openLoginItems: @MainActor () -> Void
}

/// A brief notice at the bottom of the window, with Undo where the change can be undone.
struct SettingsNotice: Identifiable {
    let id = UUID()
    let message: String
    let undo: (@MainActor () -> Void)?
}

/// The Settings window's state shared by its pages: allotd's settings, the fit preview, the
/// panel's own settings, the latest poll for the Service row, and the notice and confirmations.
@MainActor
@Observable
final class SettingsWindowModel {
    /// The pages, in the sidebar's order: id, label and SF Symbol (design/settings/DESIGN.md D3).
    static let pages: [(id: String, label: String, symbol: String)] = [
        (SettingsBanners.panelPage, "Panel", "gauge.with.dots.needle.33percent"),
        ("admission", "Admission", "scalemass"),
        ("sizes", "Sizes", "square.stack.3d.up"),
        ("commands", "Commands", "terminal"),
        ("benchmarks", "Benchmarks", "timer"),
        ("leases", "Leases", "key"),
        (SettingsBanners.servicePage, "Service", "server.rack"),
    ]

    private static let noticeTime = Duration.seconds(10)

    // The fit preview runs while a page that shows it is open.
    private static let fitPages: Set<String> = ["admission", "sizes"]

    let session: SettingsSession
    let fits: FitPreviews
    let panel: PanelModel
    let data: DataDirectory
    let number = SettingsText.numbers(.current)

    /// The latest poll, for the Service page's status row.
    private(set) var serviceStatus = ServiceStatus.starting
    private(set) var version: String?

    /// Why the last Start Service failed, for the Service row.
    private(set) var startProblem: String?

    private(set) var notice: SettingsNotice?

    /// The page picked in the sidebar, by id.
    private(set) var pageId = SettingsBanners.panelPage

    @ObservationIgnored let actions: SettingsActions

    /// Shows the confirmations as sheets on it.
    @ObservationIgnored weak var window: NSWindow?

    @ObservationIgnored private var visible = false
    @ObservationIgnored private var noticeTask: Task<Void, Never>?
    @ObservationIgnored private let announcer = SettingsAnnouncer()

    init(
        session: SettingsSession,
        panel: PanelModel,
        data: DataDirectory,
        actions: SettingsActions
    ) {
        self.session = session
        self.panel = panel
        self.data = data
        self.actions = actions
        fits = FitPreviews(session: session, timers: TaskTimers())
        session.onChange = { [weak self] in
            self?.sessionChanged()
        }
    }

    /// The picked page's label, which is also the window's title.
    var pageLabel: String {
        Self.pages.first { $0.id == pageId }?.label ?? ""
    }

    /// The port this panel dials; it follows a restart, not `config.toml`.
    var port: UInt16 {
        actions.port()
    }

    /// The save status line, or Loading while allotd has not answered yet.
    var saveStatus: String {
        session.status == .loading
            ? SettingsText.loading : SettingsText.saveStatus(session.saveStatus)
    }

    /// Takes a poll; called after every poll of the app.
    func apply(_ result: PollResult) {
        if serviceStatus != result.status {
            serviceStatus = result.status
        }
        let newVersion = result.state?.service.version ?? result.version ?? version
        if newVersion != version {
            version = newVersion
        }
        let problem = actions.startProblem()
        if problem != startProblem {
            startProblem = problem
        }
    }

    /// The window was shown or hidden: fetching runs only while it shows, and hiding sends what
    /// is pending.
    func setVisible(_ visible: Bool) {
        self.visible = visible
        session.setVisible(visible)
        fits.setActive(visible && Self.fitPages.contains(pageId))
        if visible {
            panel.refreshLogin()
        } else {
            dismissNotice()
        }
    }

    /// Shows a page of ``pages``; the page already on screen stays as it is.
    func selectPage(_ id: String) {
        guard id != pageId, Self.pages.contains(where: { $0.id == id }) else {
            return
        }
        pageId = id
        fits.setActive(visible && Self.fitPages.contains(id))
        // The new page's banners are read with the page; this takes them as already shown.
        announcer.pageShown()
        _ = announcer.update(announceView())
    }

    /// Values are fetched on focus too, so a hand edit shows without waiting for the next tick.
    func focused() {
        if visible {
            Task { try? await session.refresh() }
        }
    }

    func showNotice(_ message: String, undo: (@MainActor () -> Void)?) {
        noticeTask?.cancel()
        let shown = SettingsNotice(message: message, undo: undo)
        notice = shown
        AccessibilityNotification.Announcement(message).post()
        noticeTask = Task { [weak self] in
            try? await Task.sleep(for: Self.noticeTime)
            if !Task.isCancelled, self?.notice?.id == shown.id {
                self?.notice = nil
            }
        }
    }

    func undoNotice() {
        let undo = notice?.undo
        dismissNotice()
        undo?()
    }

    func dismissNotice() {
        noticeTask?.cancel()
        noticeTask = nil
        notice = nil
    }

    /// Asks with a sheet on the window; `false` when it is cancelled or there is no window.
    ///
    /// - Parameter isDestructive: Whether going ahead stops running work or drops what the user
    ///   made, which gives the button the system's destructive look.
    func confirm(_ confirmation: Confirmation, isDestructive: Bool = false) async -> Bool {
        guard let window, window.attachedSheet == nil else {
            return false
        }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = confirmation.title
        alert.informativeText = confirmation.body
        alert.addButtons(action: confirmation.button, isDestructive: isDestructive)
        return await withCheckedContinuation { continuation in
            alert.beginSheetModal(for: window) { answer in
                continuation.resume(returning: answer == .alertFirstButtonReturn)
            }
            alert.keepReturn()
        }
    }

    /// Stop Service, asking first while jobs run or wait.
    func stopService() async {
        if let confirmation = actions.stopConfirmation() {
            let asked = Confirmation(
                title: ServiceMenu.confirmTitle, body: confirmation, button: "Stop Service")
            guard await confirm(asked, isDestructive: true) else {
                return
            }
        }
        if let problem = await actions.stopService() {
            showNotice("The service did not stop: \(problem)", undo: nil)
        }
    }

    func run(_ action: BannerAction) {
        switch action {
        case .startService:
            actions.startService()
        case .restartService:
            Task { await restart() }
        case .updateService, .installService:
            actions.updateService()
        case .tryNow, .checkAgain:
            Task { try? await session.refresh() }
        case .openLogs:
            actions.openLogs()
        case .openFile:
            ConfigFile.open(data.configFile)
        case .applyMine:
            session.applyMine()
        case .keepFileValues:
            session.keepFileValues()
        case .saveAgain:
            Task { await session.flush() }
        }
    }

    private func restart() async {
        if let problem = await actions.restartService() {
            showNotice("The service did not restart: \(problem)", undo: nil)
        }
        try? await session.refresh()
    }

    private func sessionChanged() {
        fits.sessionChanged()
        announce()
    }

    // What the announcer holds is kept current while the window is hidden, so showing it speaks
    // nothing that was already there.
    private func announceView() -> AnnouncerView {
        let banners = SettingsBanners.banners(
            session, pageId: pageId, port: port, number: number, update: panel.serviceUpdate)
        return AnnouncerView.of(session, banners: banners, number: number)
    }

    // Only errors and outcomes are spoken without a focus change (M7.1): a field's new error, a
    // banner as it appears, and "All changes saved". The save status and the live sentences are
    // read when focus reaches them.
    private func announce() {
        let text = announcer.update(announceView())
        guard visible, !text.isEmpty, let window else {
            return
        }
        NSAccessibility.post(
            element: window, notification: .announcementRequested,
            userInfo: [
                .announcement: text,
                .priority: NSAccessibilityPriorityLevel.high.rawValue,
            ])
    }
}
