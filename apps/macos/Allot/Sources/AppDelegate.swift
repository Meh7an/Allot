import AllotKit
import AppKit
import os

@main
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Read with `log stream --predicate 'subsystem == "tech.mehran.allot"'`.
    private static let log = Logger(subsystem: "tech.mehran.allot", category: "service")

    /// The app version that last compared its service binaries with `~/.allot/bin`.
    private static let checkedVersionKey = "serviceCheckedVersion"

    private let data = DataDirectory.fromEnvironment()
    private let rules = NotificationRules()
    private var updater: ServiceUpdater?
    private var appUpdater: AppUpdater?
    private var client: DaemonClient?
    // The last service install or look at launch. It runs the allot of this bundle, so a swap
    // waits for it.
    private var serviceWork: Task<Void, Never>?
    // A hand-off that arrived before the app finished launching.
    private var pendingLink: UpdateLink?
    private var model: PanelModel?
    private var poller: DaemonPoller?
    private var panel: PanelController?
    private var notifier: Notifier?
    private var statusController: StatusItemController?
    private var ticker: CardTicker?
    private var pollTask: Task<Void, Never>?
    private var lastStatus: ServiceStatus?
    private var settingsModel: SettingsWindowModel?
    private var settingsWindow: SettingsWindowController?
    #if DEBUG
    private var scenarios: ScenarioPlayer?
    #endif

    static func main() {
        let app = NSApplication.shared
        // NSApplication holds its delegate weakly; this one lives as long as run() does.
        let delegate = AppDelegate()
        app.delegate = delegate
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        #if DEBUG
        if let name = ScenarioPlayer.requested(in: CommandLine.arguments) {
            launchScenario(name)
            return
        }
        if BesideTransport.requested(in: CommandLine.arguments) {
            launchBeside()
            return
        }
        #endif

        let model = makeModel(settingsFile: data.settingsFile)
        let notifier = Notifier()
        notifier.install()
        notifier.onPermission = { [weak model] in model?.setNotificationPermission($0) }
        self.notifier = notifier
        Task {
            await notifier.refreshPermission()
        }
        let client = DaemonClient.forInstall(data)
        self.client = client
        let poller = DaemonPoller(
            client: client,
            port: DaemonConfig.readPort(data),
            launcher: LaunchdServiceLauncher(data: data, runner: ProcessRunner()))
        self.poller = poller
        #if DEBUG
        let panel = PanelController(
            model: model, logDirectory: data.logDirectory, offersSettings: true,
            offersTestNotifications: true)
        panel.onTestNotifications = { [weak notifier] in
            notifier?.show((try? Handoff.notifications()) ?? [])
        }
        #else
        let panel = PanelController(
            model: model, logDirectory: data.logDirectory, offersSettings: true)
        #endif
        self.panel = panel
        panel.onOpenChanged = { [weak self, weak poller, weak notifier] open in
            poller?.setPanelOpen(open)
            self?.ticker?.isOpen = open
            // System Settings may have turned notifications on or off meanwhile.
            if open, let notifier {
                Task {
                    await notifier.refreshPermission()
                }
            }
        }
        panel.onStartService = { [weak self] in self?.startService() }
        panel.onUpdateService = { [weak self] in self?.updateService() }
        panel.onUpdateApp = { [weak self] in self?.updateApp() }
        panel.onSetLaunchAtLogin = { [weak self] in self?.setLaunchAtLogin($0) }
        panel.onOpenLoginItems = { AppLoginItem.openSettings() }
        notifier.onAction = { [weak self] button, target in
            self?.notificationAction(button, target: target)
        }
        poller.onUpdate = { [weak self] result in
            self?.show(result)
        }
        model.stopper = client
        model.answerer = client
        model.linker = HostApps()
        model.updateChecker = client
        model.onCheckAnswered = { [weak poller] in
            poller?.pollNow()
        }
        model.onKillSent = { [weak self] lease in
            self?.rules.noteLocalKill(lease)
        }
        model.onStopAnswered = { [weak poller] lease, kind, result in
            Self.logStop(lease, kind, result)
            poller?.pollNow()
        }
        // The next state carries the hold an answer left, so the card reads it at once.
        model.onAnswerDone = { [weak poller] _, _, _ in
            poller?.pollNow()
        }
        let controls = ServiceControls(
            status: { [weak poller] in poller?.latest?.status ?? .starting },
            stopConfirmation: { [weak poller] in
                ServiceMenu.stopConfirmation(poller?.latest?.state)
            },
            start: { [weak self] in self?.startService() },
            stop: { [weak self] in self?.stopService() },
            openSettings: { [weak self] in self?.openSettings() })
        panel.onOpenSettings = controls.openSettings
        panel.onChooseService = { controls.chooseService() }
        statusController = StatusItemController(model: model, panel: panel, controls: controls)
        settingsModel = SettingsWindowModel(
            session: SettingsSession.forInstall(client: client, data: data),
            panel: model,
            data: data,
            actions: SettingsActions(
                startService: { [weak self] in self?.startService() },
                stopConfirmation: { controls.stopConfirmation() },
                stopService: { [weak self] in await self?.stopServiceReportingProblem() },
                restartService: { [weak self] in await self?.restartService() },
                updateService: { [weak self] in self?.updateService() },
                updateApp: { [weak self] in self?.updateApp() },
                port: { [weak poller] in poller?.port ?? DaemonConfig.defaultPort },
                startProblem: { [weak poller] in poller?.startProblem },
                openLogs: { [weak panel] in panel?.openLogs() },
                setLaunchAtLogin: { [weak self] in self?.setLaunchAtLogin($0) },
                openLoginItems: { AppLoginItem.openSettings() }))
        installMainMenu()
        installAppUpdater(model)
        pollTask = Task {
            await poller.run()
        }
        checkServiceOnLaunch()
        handlePendingLink()
        if let cycle = MeasureCycle.requested(
            panel: panel, model: model, logDirectory: data.logDirectory)
        {
            Task {
                await cycle.run()
            }
        }
        Self.log.info("launched from \(Bundle.main.bundlePath, privacy: .public)")
    }

    /// Quit sends what Settings has not saved first: an edit inside the 600 ms burst or a save in
    /// flight would be lost to the exit. It waits at most two seconds.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let session = settingsModel?.session else {
            return .terminateNow
        }
        Task {
            await session.settle(timeout: .seconds(2))
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        pollTask?.cancel()
    }

    /// `allot update` hands its update to the app by URL, which also starts the app when it is
    /// not running.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let link = urls.compactMap({ UpdateLink($0) }).first else {
            return
        }
        pendingLink = link
        handlePendingLink()
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool {
        true
    }

    /// The Dock icon while Settings shows, or opening the app again, opens Settings.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        openSettings()
        return false
    }

    /// Closing Settings must never quit a menu bar app.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    // Settings, login item, drive names and the ticker, shared by the real app and scenarios.
    private func makeModel(settingsFile: URL) -> PanelModel {
        let store = SettingsStore(file: settingsFile)
        let model = PanelModel(settings: store.load())
        #if DEBUG
        model.loginItem = MemoryLoginItem()
        #else
        let loginItem = AppLoginItem()
        loginItem.onChange = { [weak model] in model?.refreshLogin() }
        model.loginItem = loginItem
        #endif
        model.volumeName = { VolumeNames.name(mountedAt: $0) }
        TextScale.shared.size = model.settings.textSize
        model.onSettingsChanged = { settings in
            TextScale.shared.size = settings.textSize
            do {
                try store.save(settings)
            } catch {
                let reason = String(describing: error)
                Self.log.error(
                    "saving \(settingsFile.path, privacy: .public): \(reason, privacy: .public)")
            }
        }
        let ticker = CardTicker(model: model)
        self.ticker = ticker
        model.onRefresh = { [weak ticker] in
            ticker?.reschedule()
        }
        self.model = model
        return model
    }

    private func show(_ result: PollResult) {
        guard let model, let poller, let panel else {
            return
        }
        model.apply(result, lastKnown: poller.lastKnown, startProblem: poller.startProblem)
        settingsModel?.apply(result)
        panel.prepareOnce()
        logStatusChange(result)
        let update = rules.observe(
            status: result.status, live: result.state, lastKnown: poller.lastKnown,
            toggles: model.settings.notifications, panelOpen: panel.isOpen,
            appVersion: model.appVersion,
            notificationsOff: model.notificationPermission.isOff)
        notifier?.apply(update)
        if let version = update.announce {
            announce(version)
        }
        if model.snapshot.showsFirstRunForTheFirstTime(model.settings) {
            showFirstRun(model, panel)
        }
    }

    // Once ever: Launch at login takes its default, on, the panel opens by itself, and macOS
    // asks whether the app may notify.
    private func showFirstRun(_ model: PanelModel, _ panel: PanelController) {
        model.updateSettings { $0.firstRunShown = true }
        if model.login.canToggle {
            setLaunchAtLogin(true)
        }
        notifier?.requestPermission()
        panel.open()
        Self.log.info("first run shown")
    }

    private func startService() {
        #if DEBUG
        if let scenarios {
            scenarios.startService()
            return
        }
        #endif
        guard let poller else {
            return
        }
        Task {
            if let problem = await poller.startService() {
                Self.log.error("start service: \(problem, privacy: .public)")
            } else {
                Self.log.info("start service: launched")
            }
        }
    }

    // The app updates itself from releases; a run that is not from an app bundle cannot.
    private func installAppUpdater(_ model: PanelModel) {
        guard let app = InstalledApp(bundle: Bundle.main) else {
            return
        }
        let appUpdater = AppUpdater(
            app: app, folder: AppUpdater.defaultFolder(bundleId: app.bundleId))
        appUpdater.removeInstalled()
        appUpdater.onChange = { [weak model] run in
            model?.setAppUpdateRun(run)
            Self.logAppUpdate(run)
        }
        appUpdater.beforeSwap = { [weak self] in
            await self?.serviceWork?.value
        }
        appUpdater.onSwapped = {
            Self.log.info("app swapped; quitting for the new one to open")
            // From the run loop, not from the updater's task: terminate waits in a nested run
            // loop for the reply applicationShouldTerminate sends from another task, which
            // cannot run while this one is still on the main queue.
            NSApp.perform(#selector(NSApplication.terminate(_:)), with: nil, afterDelay: 0)
        }
        self.appUpdater = appUpdater
        model.appVersion = app.version
    }

    // Update in the banner, Settings or the notification.
    private func updateApp() {
        guard let appUpdater, let version = model?.updateView.version else {
            return
        }
        notifier?.withdraw([NotificationText.updateAvailableTag])
        Task {
            await appUpdater.update(to: version)
        }
    }

    // Any app or web page can open an update link, so only a running `allot update` of that
    // release updates without a click; otherwise the panel opens and the user decides.
    private func handlePendingLink() {
        guard let link = pendingLink, let appUpdater else {
            return
        }
        pendingLink = nil
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        let asked = link.isFromRunningUpdate(data.updateOutcomeFile, nowMs: nowMs)
        let version = link.version.description
        Self.log.info("update link for \(version, privacy: .public), asked \(asked)")
        guard asked, link.version >= appUpdater.app.version else {
            panel?.open()
            return
        }
        guard link.version > appUpdater.app.version else {
            // The app is current already, so only the service is left to install.
            let earlier = serviceWork
            serviceWork = Task {
                await earlier?.value
                await installServiceIfBehind()
            }
            return
        }
        Task {
            await appUpdater.update(to: link.version)
        }
    }

    private func installServiceIfBehind() async {
        guard let updater, model?.serviceUpdate?.installing != true,
              let bundled = await updater.bundledVersion()
        else {
            return
        }
        let installed = await updater.installedService()
        let plan = ServiceUpdatePlan.decide(
            installed: installed, bundled: bundled, firstRunOfVersion: true)
        switch plan {
        case .upToDate:
            return
        case .offer(let update), .installNow(let update):
            await installService(update)
        }
    }

    private func announce(_ version: String) {
        guard let client else {
            return
        }
        Task {
            if let problem = try? await client.announceUpdate(version) {
                Self.log.error("announce update: \(problem, privacy: .public)")
            }
        }
    }

    private static func logAppUpdate(_ run: AppUpdateRun?) {
        guard let run else {
            return
        }
        let version = run.version.description
        switch run.phase {
        case .updating:
            log.info("updating the app to \(version, privacy: .public)")
        case .failed(let reason):
            log.error("app update to \(version, privacy: .public): \(reason, privacy: .public)")
        case .handedOver(let handOver):
            let reason = handOver.reason
            log.error("app update to \(version, privacy: .public): \(reason, privacy: .public)")
        }
    }

    /// Compares the service binaries the app carries with `~/.allot/bin`: the first run of an
    /// app version installs them at once, a later run offers Update Service. It never
    /// downgrades, and a build without them (as from Xcode) does nothing.
    private func checkServiceOnLaunch() {
        let updater = ServiceUpdater(
            bundle: Bundle.main.bundleURL, data: data, runner: ProcessRunner())
        self.updater = updater
        serviceWork = Task {
            guard let bundled = await updater.bundledVersion() else {
                return
            }
            let installed = await updater.installedService()
            let appVersion = Bundle.main.object(
                forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
            let defaults = UserDefaults.standard
            let firstRun = defaults.string(forKey: Self.checkedVersionKey) != appVersion
            defaults.set(appVersion, forKey: Self.checkedVersionKey)
            let plan = ServiceUpdatePlan.decide(
                installed: installed, bundled: bundled, firstRunOfVersion: firstRun)
            switch plan {
            case .upToDate:
                Self.log.info("service \(bundled.description, privacy: .public) or newer installed")
            case .offer(let update):
                Self.log.info("service update to \(bundled.description, privacy: .public) offered")
                model?.setServiceUpdate(update)
            case .installNow(let update):
                await installService(update)
            }
        }
    }

    // Update Service in the panel or Settings.
    private func updateService() {
        guard let update = model?.serviceUpdate, !update.installing else {
            return
        }
        serviceWork = Task {
            await installService(update)
        }
    }

    private func installService(_ update: ServiceUpdate) async {
        guard let updater, let model else {
            return
        }
        var running = update
        running.installing = true
        running.problem = nil
        model.setServiceUpdate(running)
        rules.expectStop()
        let problem = await updater.install()
        let installed = await updater.installedService()
        let left = ServiceUpdatePlan.decide(
            installed: installed, bundled: update.bundled, firstRunOfVersion: false)
        let version = update.bundled.description
        if problem == nil, left == .upToDate {
            model.setServiceUpdate(nil)
            notifier?.show([NotificationText.serviceUpdated(to: update.bundled)])
            Self.log.info("service updated to \(version, privacy: .public)")
        } else {
            let reason = problem ?? "~/.allot/bin still holds an older allotd"
            var failed = ServiceUpdate(installed: installed, bundled: update.bundled)
            failed.problem = reason
            // Binaries that are current after all need no button.
            model.setServiceUpdate(left == .upToDate ? nil : failed)
            notifier?.show([NotificationText.serviceNotUpdated(reason)])
            Self.log.error(
                "service update to \(version, privacy: .public): \(reason, privacy: .public)")
        }
        poller?.pollNow()
    }

    // Built on the first open; a Debug scenario has no Settings.
    private func openSettings() {
        guard let settingsModel else {
            return
        }
        panel?.close()
        let window = settingsWindow ?? SettingsWindowController(model: settingsModel)
        settingsWindow = window
        window.show()
    }

    private func restartService() async -> String? {
        guard let poller else {
            return "the app does not poll the service"
        }
        rules.expectStop()
        let port = DaemonConfig.readPort(data)
        let problem = await poller.restartService(port: port)
        if let problem {
            Self.log.error("restart service: \(problem, privacy: .public)")
        } else {
            Self.log.info("restart service: launched on port \(port)")
        }
        return problem
    }

    /// An app menu with Settings… and Quit, File › Close and an Edit menu. It shows only while
    /// Settings puts the app in the Dock, but its keys work in the Settings window always:
    /// Cmd-W, Cmd-Q, and copy and paste in its fields (DESIGN.md R5).
    private func installMainMenu() {
        let main = NSMenu()
        let appMenu = NSMenu(title: "Allot")
        let settings = appMenu.addItem(
            withTitle: ServiceMenu.settingsTitle, action: #selector(openSettingsFromMenu),
            keyEquivalent: ",")
        settings.target = self
        appMenu.addItem(.separator())
        appMenu.addItem(
            withTitle: "Quit Allot", action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q")
        main.addSubmenu(appMenu)

        let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(
            withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        main.addSubmenu(fileMenu)

        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(
            withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(
            withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        main.addSubmenu(editMenu)
        NSApp.mainMenu = main
    }

    @objc private func openSettingsFromMenu() {
        openSettings()
    }

    private func stopService() {
        Task {
            _ = await stopServiceReportingProblem()
        }
    }

    // The panel and menu only log a refused stop; Settings shows it as a notice.
    private func stopServiceReportingProblem() async -> String? {
        guard let poller else {
            return "the app does not poll the service"
        }
        rules.expectStop()
        let problem = await poller.stopService()
        if let problem {
            Self.log.error("stop service: \(problem, privacy: .public)")
        } else {
            Self.log.info("stop service: accepted")
        }
        return problem
    }

    private func setLaunchAtLogin(_ on: Bool) {
        do {
            try model?.setLaunchAtLogin(on)
            Self.log.info("launch at login \(on ? "on" : "off", privacy: .public)")
        } catch {
            let state = on ? "on" : "off"
            let reason = String(describing: error)
            Self.log.error(
                "launch at login \(state, privacy: .public): \(reason, privacy: .public)")
        }
    }

    private func notificationAction(_ button: NotificationButton?, target: String?) {
        switch button {
        case .startService:
            startService()
        case .openLogs:
            panel?.openLogs()
        case .update:
            panel?.open()
            updateApp()
        case .show, nil:
            panel?.open(scrollingTo: target)
        }
    }

    private func logStatusChange(_ result: PollResult) {
        guard result.status != lastStatus else {
            return
        }
        lastStatus = result.status
        let status = String(describing: result.status)
        let detail = result.detail ?? result.version ?? ""
        // The detail can hold the account name, as in the path of the token file.
        Self.log.info("service \(status, privacy: .public): \(detail, privacy: .private)")
    }

    private static func logStop(_ lease: Int64, _ kind: StopKind, _ result: StopResult) {
        let verb = kind == .kill ? "kill" : "remove"
        let outcome = if result.ended {
            result.text.isEmpty ? "ended" : "ended, \(result.text)"
        } else {
            "refused: \(result.text)"
        }
        log.info("\(verb, privacy: .public) of lease \(lease): \(outcome, privacy: .public)")
    }

    #if DEBUG
    // A scenario never polls and never notifies: it shows the handoff's state, its own stopper
    // ends jobs, and its settings live in tray-scenario.json.
    private func launchScenario(_ name: String) {
        let model = makeModel(
            settingsFile: data.root.appendingPathComponent("tray-scenario.json"))
        let player = ScenarioPlayer(model: model)
        let panel = PanelController(
            model: model, logDirectory: data.logDirectory, scenarios: Handoff.scenarioNames)
        self.panel = panel
        panel.onOpenChanged = { [weak self] open in
            self?.ticker?.isOpen = open
        }
        panel.onShowScenario = { [weak self] in
            self?.showScenario($0)
        }
        panel.onStartService = { [weak self] in self?.startService() }
        panel.onSetLaunchAtLogin = { [weak self] in self?.setLaunchAtLogin($0) }
        panel.onOpenLoginItems = { AppLoginItem.openSettings() }
        scenarios = player
        statusController = StatusItemController(model: model, panel: panel)
        showScenario(name)
        if model.snapshot.showsFirstRunForTheFirstTime(model.settings) {
            model.updateSettings { $0.firstRunShown = true }
            panel.open()
        }
    }

    // Beside the installed app, on the real allotd: the jobs, Kill and the links work, but it
    // never notifies, installs, updates or starts anything, has no Settings, and keeps its own
    // settings in tray-beside.json.
    private func launchBeside() {
        let model = makeModel(settingsFile: data.root.appendingPathComponent("tray-beside.json"))
        let client = DaemonClient(
            port: DaemonConfig.readPort(data), tokenFile: data.tokenFile,
            transport: BesideTransport())
        self.client = client
        let poller = DaemonPoller(client: client, port: DaemonConfig.readPort(data))
        self.poller = poller
        let panel = PanelController(model: model, logDirectory: data.logDirectory)
        self.panel = panel
        panel.onOpenChanged = { [weak self, weak poller] open in
            poller?.setPanelOpen(open)
            self?.ticker?.isOpen = open
        }
        poller.onUpdate = { [weak model, weak poller, weak panel] result in
            model?.apply(result, lastKnown: poller?.lastKnown)
            panel?.prepareOnce()
        }
        model.stopper = client
        model.answerer = client
        model.linker = HostApps()
        model.onStopAnswered = { [weak poller] _, _, _ in
            poller?.pollNow()
        }
        model.onAnswerDone = { [weak poller] _, _, _ in
            poller?.pollNow()
        }
        statusController = StatusItemController(model: model, panel: panel)
        pollTask = Task {
            await poller.run()
        }
        Self.log.info("launched beside from \(Bundle.main.bundlePath, privacy: .public)")
    }

    private func showScenario(_ name: String) {
        do {
            try scenarios?.show(name)
            Self.log.info("showing scenario \(name, privacy: .public)")
        } catch {
            Self.log.error("no scenario \(name, privacy: .public)")
        }
    }
    #endif
}

private extension NSMenu {
    func addSubmenu(_ submenu: NSMenu) {
        let item = NSMenuItem(title: submenu.title, action: nil, keyEquivalent: "")
        item.submenu = submenu
        addItem(item)
    }
}
