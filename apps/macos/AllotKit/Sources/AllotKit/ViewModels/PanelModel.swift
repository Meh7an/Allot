import AllotContract
import Observation

/// How the panel behaves toward other windows.
public enum PanelMode: Sendable, Equatable {
    /// Closes on a click elsewhere, an app switch or Esc; sits above app windows.
    case lightDismiss

    /// Stays until closed from the menu bar; a normal window that others can cover.
    case stayOpen

    /// Stay open, floating above app windows on every Space and draggable by its header.
    case pinned

    public var isStayOpen: Bool {
        self != .lightDismiss
    }

    public var isPinned: Bool {
        self == .pinned
    }
}

/// The state the panel and the menu bar item render: the latest snapshot, the Resources card,
/// the service-down banner, the newer app release, the panel's mode, the Kill, Remove and
/// resize answers of each card, and the settings and login item behind the menus and the first-run card.
@MainActor
@Observable
public final class PanelModel {
    public private(set) var snapshot: PanelSnapshot
    public private(set) var menuBar: MenuBarStatus
    public private(set) var mode = PanelMode.lightDismiss
    public private(set) var resources = ResourcesView.hidden

    /// The banner while the service is down or the app carries a newer one, else `nil`.
    public private(set) var banner: ServiceBanner?

    /// The newer service the app carries, which Update Service installs; Settings shows it too.
    /// Changed through ``setServiceUpdate(_:)``.
    public private(set) var serviceUpdate: ServiceUpdate?

    /// The newer app release: the panel's update banner and Settings › Service.
    public private(set) var updateView = AppUpdateView.hidden

    /// `tray.json`, loaded at launch; changed through ``updateSettings(_:)``.
    public private(set) var settings: TraySettings

    /// The login item as last read; ``refreshLogin()`` reads it again.
    public private(set) var login = LoginItemStatus.off

    /// Whether macOS lets the app notify, as last read; the app reads it when the panel opens.
    public private(set) var notificationPermission = NotificationPermission.notAsked

    /// The latest poll's status, for the menus' Stop or Start Service; set only when it changes,
    /// so the menu is not rebuilt on every poll.
    public private(set) var serviceStatus = ServiceStatus.starting

    /// The row a notification's Show asked for (`job:<lease>` or `recent`), until the panel
    /// has scrolled to it; empty for the top.
    public var scrollTarget: String?

    /// Sends Kill and Remove; without one, presses only change the cards.
    @ObservationIgnored public var stopper: (any JobStopper)?

    /// Sends the answers to a resize; without one, answers do nothing.
    @ObservationIgnored public var answerer: (any JobAnswerer)?

    /// The app's login item; without one, Launch at login stays off.
    @ObservationIgnored public var loginItem: (any LoginItem)? {
        didSet {
            refreshLogin()
        }
    }

    /// The running app's version; without one the app offers no update.
    @ObservationIgnored public var appVersion: ServiceVersion? {
        didSet {
            refresh()
        }
    }

    /// Sends Check now; without one it does nothing.
    @ObservationIgnored public var updateChecker: (any UpdateChecker)?

    /// Called when allotd has answered Check now, so the caller can poll at once.
    @ObservationIgnored public var onCheckAnswered: (() -> Void)?

    /// Called after every change of ``settings``, so the caller can save them.
    @ObservationIgnored public var onSettingsChanged: ((TraySettings) -> Void)?

    /// Called right before a Kill goes to allotd, so the notification rules know it is ours.
    @ObservationIgnored public var onKillSent: ((Int64) -> Void)?

    /// The volume name mounted at a drive's mount point, for the drive rows.
    @ObservationIgnored public var volumeName: (String) -> String? = { _ in nil }

    /// Called after every rebuild of the snapshot, so the caller can time the next one.
    @ObservationIgnored public var onRefresh: (() -> Void)?

    /// Called when allotd has answered a Kill or Remove, so the caller can poll at once.
    @ObservationIgnored public var onStopAnswered: ((Int64, StopKind, StopResult) -> Void)?

    /// Called when allotd has answered an answer to a resize, so the caller can poll at once.
    @ObservationIgnored public var onAnswerDone: ((Int64, ResizeAnswer, AnswerResult) -> Void)?

    /// Says something to VoiceOver; called only while the panel is open.
    @ObservationIgnored public var onAnnounce: ((String) -> Void)?

    /// Debug scenarios: stops shown as they are until the first press.
    @ObservationIgnored public var frozenStops: [Int64: StopView] = [:]

    /// Brings a job's app forward and opens its folder; without one, links do nothing.
    @ObservationIgnored public var linker: (any JobLinker)? {
        didSet {
            refresh()
        }
    }

    /// Called when a link worked and the panel is not kept open, so the caller can close it.
    @ObservationIgnored public var onLinkDone: (() -> Void)?

    private struct LinkNote {
        let text: String
        let until: ContinuousClock.Instant
    }

    private let stops: JobStops
    private let answers = JobAnswers()
    private let clock: StateClock
    private let now: () -> ContinuousClock.Instant
    // A name that was not found stays unknown for the lease's life: the app does not change.
    @ObservationIgnored private var appNames: [Int64: String?] = [:]
    @ObservationIgnored private var appGone: Set<Int64> = []
    @ObservationIgnored private var notes: [Int64: LinkNote] = [:]
    @ObservationIgnored private var status = ServiceStatus.starting
    @ObservationIgnored private var shown: UiState?
    @ObservationIgnored private var lastKnown: UiState?
    @ObservationIgnored private var startProblem: String?
    @ObservationIgnored private var updateStatus: UpdateStatus?
    @ObservationIgnored private var updateRun: AppUpdateRun?
    @ObservationIgnored private var checkPress = UpdateCheckPress()
    @ObservationIgnored private var checkPressedIn: UpdateState?
    @ObservationIgnored private var announcer = PanelAnnouncer()
    @ObservationIgnored private var isPanelOpen = false

    /// Until the first poll answers, the service is assumed to be starting.
    ///
    /// - Parameter now: The local clock that ticks times and stops; the tests pass their own.
    public init(
        settings: TraySettings = TraySettings(),
        now: @escaping () -> ContinuousClock.Instant = { .now }
    ) {
        let snapshot = PanelSnapshot.from(status: .starting, state: nil)
        self.snapshot = snapshot
        menuBar = MenuBarStatus.from(snapshot)
        self.settings = settings
        stops = JobStops(now: now)
        clock = StateClock(now: now)
        self.now = now
    }

    /// The time until a card changes by itself (a countdown second, a hold or a failure note
    /// ending), or `nil`.
    public var nextStopChange: Duration? {
        let instant = now()
        let note = notes.values.map { $0.until - instant }.min()
        return [stops.nextChange, note].compactMap { $0 }.min()
    }

    /// Shows a poll; while allotd is not running, the jobs come from `lastKnown`.
    ///
    /// - Parameter startProblem: Why the last Start Service failed, for the banner.
    public func apply(_ result: PollResult, lastKnown: UiState?, startProblem: String? = nil) {
        status = result.status
        if serviceStatus != result.status {
            serviceStatus = result.status
        }
        shown = result.state ?? lastKnown
        self.lastKnown = lastKnown
        self.startProblem = startProblem
        updateStatus = result.state?.update
        // A refused Check now stays until allotd's state moves on.
        if checkPress.problem != nil && updateStatus?.state != checkPressedIn {
            checkPress = UpdateCheckPress()
        }
        clock.received(result.state)
        appGone = []
        if let live = result.state {
            stops.observe(live)
            answers.observe(live)
        } else {
            stops.cancelConfirms()
        }
        refresh()
    }

    /// Shows the newer service the app carries, its install running or failed, or none.
    public func setServiceUpdate(_ update: ServiceUpdate?) {
        guard update != serviceUpdate else {
            return
        }
        serviceUpdate = update
        refresh()
    }

    /// Shows the app's own update under way or not finished, or none.
    public func setAppUpdateRun(_ run: AppUpdateRun?) {
        guard run != updateRun else {
            return
        }
        updateRun = run
        refresh()
    }

    /// Check now: one at a time.
    ///
    /// - Returns: The request to allotd, for the tests to await.
    @discardableResult
    public func pressCheckForUpdate() -> Task<Void, Never>? {
        guard !checkPress.pending, let updateChecker else {
            return nil
        }
        checkPress = UpdateCheckPress(pending: true)
        checkPressedIn = updateStatus?.state
        refresh()
        return Task { [weak self] in
            let problem: String?
            do {
                problem = try await updateChecker.checkForUpdate()
            } catch {
                // Only an app quitting cancels a check.
                return
            }
            guard let self else {
                return
            }
            checkPress = UpdateCheckPress(problem: problem)
            refresh()
            onCheckAnswered?()
        }
    }

    /// Rebuilds the snapshot for the current moment, so times tick between polls.
    public func refresh() {
        stops.expire()
        let jobs = status == .running ? shown.map(stops.merge) : nil
        let next = PanelSnapshot.from(
            status: status,
            state: shown,
            jobs: jobs,
            stops: frozenStops.isEmpty ? stops.views : frozenStops,
            answers: answers.views,
            nowMs: clock.nowMs,
            firstRun: FirstRunState(
                isDone: settings.firstRunDone, login: login,
                notificationsOff: notificationPermission.isOff),
            links: linkState())
        // Observation reports every assignment, so equal values are skipped.
        if next != snapshot {
            snapshot = next
            let status = MenuBarStatus.from(next)
            if status != menuBar {
                menuBar = status
            }
        }
        let card = ResourcesView.from(
            status: status, state: shown, toggles: settings.meters,
            expanded: settings.resourcesExpanded, volumeName: volumeName)
        if card != resources {
            resources = card
        }
        let banner = ServiceBanner.from(
            status: status, lastKnown: lastKnown, startProblem: startProblem,
            update: serviceUpdate)
        if banner != self.banner {
            self.banner = banner
        }
        let updateView = AppUpdateView.from(
            status: status, update: updateStatus, appVersion: appVersion, run: updateRun,
            press: checkPress)
        if updateView != self.updateView {
            self.updateView = updateView
        }
        if isPanelOpen {
            announcer.observe(snapshot).forEach { onAnnounce?($0) }
        }
        onRefresh?()
    }

    /// The panel opened or closed. It announces only while open, starting from what it opens on.
    public func setPanelOpen(_ open: Bool) {
        isPanelOpen = open
        if open {
            announcer.reset()
            _ = announcer.observe(snapshot)
        }
    }

    /// Changes `tray.json`'s settings, shows the change and hands them to be saved.
    public func updateSettings(_ change: (inout TraySettings) -> Void) {
        var next = settings
        change(&next)
        guard next != settings else {
            return
        }
        settings = next
        refresh()
        onSettingsChanged?(next)
    }

    /// The Resources card's header: expanded shows the rows, collapsed the summary.
    public func toggleResources() {
        updateSettings { $0.resourcesExpanded.toggle() }
    }

    /// Reads the login item again: System Settings can change it at any time.
    public func refreshLogin() {
        let status = loginItem?.status ?? .off
        if status != login {
            login = status
            refresh()
        }
    }

    /// Shows the notification permission macOS reports, in the menu and the first-run card.
    public func setNotificationPermission(_ permission: NotificationPermission) {
        guard permission != notificationPermission else {
            return
        }
        notificationPermission = permission
        refresh()
    }

    /// The first-run card's switch and the menus' Launch at Login.
    ///
    /// - Throws: Why macOS refused the change; the switch shows the login item as it is.
    public func setLaunchAtLogin(_ on: Bool) throws {
        defer {
            refreshLogin()
        }
        try loginItem?.set(on)
    }

    /// The first-run card's Done.
    public func finishFirstRun() {
        updateSettings { $0.firstRunDone = true }
    }

    /// A press of Kill, or of Kill? within its countdown.
    ///
    /// - Returns: The request to allotd when the press sends one, for the tests to await.
    @discardableResult
    public func pressKill(_ lease: Int64) -> Task<Void, Never>? {
        frozenStops = [:]
        // A card answering a resize has no Kill.
        guard !answers.isSending(lease) else {
            return nil
        }
        let press = stops.pressKill(lease)
        refresh()
        guard press == .send else {
            return nil
        }
        onKillSent?(lease)
        return send(lease, .kill)
    }

    /// A press of Remove on a queued request.
    ///
    /// - Returns: The request to allotd when the press sends one, for the tests to await.
    @discardableResult
    public func pressRemove(_ lease: Int64) -> Task<Void, Never>? {
        frozenStops = [:]
        let sends = stops.pressRemove(lease)
        refresh()
        return sends ? send(lease, .remove) : nil
    }

    /// A press of More, Keep or Pin under a running job's resize line.
    ///
    /// - Returns: The request to allotd when the press sends one, for the tests to await.
    @discardableResult
    public func pressAnswer(_ lease: Int64, _ answer: ResizeAnswer) -> Task<Void, Never>? {
        frozenStops = [:]
        // Kill and an answer never run together on one card.
        guard let answerer, stops.views[lease] == nil,
            let job = shown?.active.first(where: { $0.lease.id == lease }),
            answers.press(lease)
        else {
            return nil
        }
        let name = job.process?.name ?? job.lease.label
        refresh()
        return Task { [weak self] in
            let result: AnswerResult
            do {
                result = try await answerer.answer(lease, answer)
            } catch {
                // Only an app quitting cancels an answer.
                return
            }
            guard let self else {
                return
            }
            answers.finished(lease, result)
            refresh()
            if result.answered && isPanelOpen {
                onAnnounce?(result.announcement(answer, name: name))
            }
            onAnswerDone?(lease, answer, result)
        }
    }

    /// Whether a Kill? confirm is up, which Esc cancels before it closes the panel.
    public var isConfirming: Bool {
        stops.isConfirming
    }

    /// Esc, the panel losing focus or closing: every Kill? goes back to Kill.
    ///
    /// - Returns: True when any confirm was cancelled.
    @discardableResult
    public func cancelConfirms() -> Bool {
        guard stops.cancelConfirms() else {
            return false
        }
        refresh()
        return true
    }

    /// Focus left a card's Kill?: only that card goes back to Kill, since the press that moved
    /// the focus may be another card's.
    public func cancelConfirm(_ lease: Int64) {
        if stops.cancel(lease) {
            refresh()
        }
    }

    /// A click on a card's command, or its menu's Show: brings the job's app forward.
    ///
    /// - Returns: The bring-forward when the command is a link, for the tests to await.
    @discardableResult
    public func pressShow(_ lease: Int64) -> Task<Void, Never>? {
        guard let linker, let row = row(lease), row.links.command else {
            return nil
        }
        let chain = row.hostChain
        let app = row.appName
        return Task { [weak self] in
            let outcome = await linker.bring(chain: chain)
            self?.linkDone(
                lease, note: LinkText.note(outcome, app: app), appGone: outcome == .gone)
        }
    }

    /// A click on a card's project name, or its menu's Open in Finder: opens the folder.
    public func pressOpenFolder(_ lease: Int64) {
        guard let linker, let row = row(lease), row.links.folder else {
            return
        }
        let outcome = linker.openFolder(row.session.projectPath)
        linkDone(
            lease, note: LinkText.note(outcome, folderName: row.session.project), appGone: false)
    }

    private func row(_ lease: Int64) -> JobRow? {
        snapshot.groups.lazy.flatMap(\.jobs).first { $0.id == lease }
    }

    // A failure keeps the panel open and shows its note, which a second click restarts.
    private func linkDone(_ lease: Int64, note: String, appGone gone: Bool) {
        guard !note.isEmpty else {
            if notes.removeValue(forKey: lease) != nil {
                refresh()
            }
            if !mode.isStayOpen {
                onLinkDone?()
            }
            return
        }
        notes[lease] = LinkNote(text: note, until: now() + LinkText.noteDuration)
        if gone {
            appGone.insert(lease)
        }
        refresh()
        if isPanelOpen {
            onAnnounce?(note)
        }
    }

    private func linkState() -> LinkState {
        let instant = now()
        notes = notes.filter { $0.value.until > instant }
        if let linker, let shown, status == .running {
            let leases = Set(shown.active.map(\.lease.id))
            appNames = appNames.filter { leases.contains($0.key) }
            for job in shown.active where !job.hostChain.isEmpty && appNames[job.lease.id] == nil {
                appNames[job.lease.id] = .some(linker.appName(chain: job.hostChain))
            }
        }
        var state = LinkState()
        state.appNames = appNames.compactMapValues { $0 }
        state.appGone = appGone
        state.notes = notes.mapValues(\.text)
        return state
    }

    /// Opening from the menu bar always starts in light-dismiss mode.
    public func resetForOpen() {
        mode = .lightDismiss
    }

    /// Stay open on, or off; turning it off also unpins.
    public func toggleStayOpen() {
        mode = mode.isStayOpen ? .lightDismiss : .stayOpen
    }

    /// Pin exists only while Stay open is on.
    public func togglePinned() {
        switch mode {
        case .lightDismiss: break
        case .stayOpen: mode = .pinned
        case .pinned: mode = .stayOpen
        }
    }

    private func send(_ lease: Int64, _ kind: StopKind) -> Task<Void, Never>? {
        guard let stopper else {
            return nil
        }
        return Task { [weak self] in
            let answer: StopResult?
            if kind == .kill {
                answer = try? await stopper.kill(lease)
            } else {
                answer = try? await stopper.remove(lease)
            }
            // Only an app quitting cancels a stop.
            guard let self, let answer else {
                return
            }
            stops.finished(lease, answer)
            refresh()
            onStopAnswered?(lease, kind, answer)
        }
    }
}
