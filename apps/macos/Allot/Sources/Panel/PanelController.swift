import AllotKit
import AppKit
import Observation
import SwiftUI

/// Shows the panel under the status item and implements light dismiss, Stay open and Pin.
///
/// Light dismiss needs three signals at once: resign key catches Cmd-Tab, a global mouse-down
/// monitor catches clicks in other apps, the desktop and the menu bar, and an app activating
/// catches some switches first.
@MainActor
final class PanelController: NSObject, NSWindowDelegate {
    private static let gap: CGFloat = 6
    private static let edgeMargin: CGFloat = 8
    private static let reopenGuard = Duration.milliseconds(300)

    // Mehran's picks in the M0.2 probe: the close fade, and unpinning's slide back under the
    // status item.
    private static let closeFade = 0.2
    private static let slideBack = 0.25

    weak var statusButton: NSStatusBarButton?

    /// Called when the panel opens or closes.
    var onOpenChanged: ((Bool) -> Void)?

    /// Debug builds: shows a handoff scenario picked under More options.
    var onShowScenario: ((String) -> Void)?

    /// The banner's Start Service.
    var onStartService: (() -> Void)?

    /// The banner's Update Service.
    var onUpdateService: (() -> Void)?

    /// The update banner's Update.
    var onUpdateApp: (() -> Void)?

    /// The first-run card's Launch at Login.
    var onSetLaunchAtLogin: ((Bool) -> Void)?

    /// The first-run card's Open Login Items.
    var onOpenLoginItems: (() -> Void)?

    /// More options › Settings….
    var onOpenSettings: (() -> Void)?

    /// More options › Stop or Start Service.
    var onChooseService: (() -> Void)?

    /// Debug builds: More options › Test Notifications.
    var onTestNotifications: (() -> Void)?

    private let model: PanelModel
    private let logDirectory: URL
    private let scenarios: [String]
    private let offersSettings: Bool
    private let offersTestNotifications: Bool
    private let layout = PanelLayout()
    private let panel = AllotPanel()
    private let container = TopAnchoredView()
    private var installedLook: PanelLook?
    private var headerHosting: NSHostingView<PanelHeaderView>?
    private var bodyHosting: NSHostingView<PanelView>?
    private var headerHeight: CGFloat = 0
    private var bodyHeight: CGFloat = 0
    private var isShown = false
    private var isPrepared = false
    private var showGeneration = 0
    private var contentHeight: CGFloat = 0
    private var clickMonitor: Any?
    private var activationObserver: NSObjectProtocol?
    private var statusMoveObserver: NSObjectProtocol?
    private var lastOutsideClose: ContinuousClock.Instant?

    /// - Parameters:
    ///   - scenarios: Debug builds: the handoff scenarios More options lists.
    ///   - offersSettings: More options lists Settings… and Stop or Start Service; a Debug
    ///     scenario has neither.
    ///   - offersTestNotifications: Debug builds: More options lists Test Notifications.
    init(
        model: PanelModel,
        logDirectory: URL,
        scenarios: [String] = [],
        offersSettings: Bool = false,
        offersTestNotifications: Bool = false
    ) {
        self.model = model
        self.logDirectory = logDirectory
        self.scenarios = scenarios
        self.offersSettings = offersSettings
        self.offersTestNotifications = offersTestNotifications
        super.init()
        installContent()
    }

    var isOpen: Bool {
        isShown
    }

    /// Opens the panel, or keeps it open, scrolled to a notification's row.
    func open(scrollingTo target: String?) {
        if !isShown {
            open()
        }
        model.scrollTarget = target ?? ""
    }

    // MARK: - Open and close

    func toggle() {
        if isShown {
            close()
            return
        }
        // On macOS 27 a click on the status item reaches the global monitor before the button,
        // which has already closed the panel; that click was the closing one.
        if let lastOutsideClose, ContinuousClock.now - lastOutsideClose < Self.reopenGuard {
            self.lastOutsideClose = nil
            return
        }
        open()
    }

    func open() {
        // Reopening always starts in light-dismiss mode, under the status item. Login Items
        // may have changed in System Settings meanwhile.
        model.resetForOpen()
        model.refreshLogin()
        applyMode()
        attachContent()
        layout.maxHeight = maxHeight(on: statusScreen)
        measureContent()

        // At once, like the system's own menu bar panels. Through the animator as well, so a
        // close fade or a slide back still running does not win.
        let frame = anchoredFrame()
        showGeneration += 1
        isShown = true
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0
            panel.animator().alphaValue = 1
            panel.animator().setFrame(frame, display: false)
        }
        panel.alphaValue = 1
        panel.setFrame(frame, display: false)
        panel.orderFrontRegardless()
        panel.makeKey()
        // The handoff starts on the first control, which only keyboard navigation can focus.
        if NSApp.isFullKeyboardAccessEnabled {
            panel.selectNextKeyView(nil)
        }
        installDismissMonitors()
        model.setPanelOpen(true)
        onOpenChanged?(true)
    }

    func close(outsideClick: Bool = false) {
        guard isShown else {
            return
        }
        isShown = false
        model.cancelConfirms()
        model.setPanelOpen(false)
        removeDismissMonitors()
        lastOutsideClose = outsideClick ? ContinuousClock.now : nil
        onOpenChanged?(false)

        showGeneration += 1
        let generation = showGeneration
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Self.closeFade
            panel.animator().alphaValue = 0
        } completionHandler: {
            MainActor.assumeIsolated {
                // A reopen during the fade owns the panel now.
                if generation == self.showGeneration {
                    self.panel.orderOut(nil)
                    self.detachContent()
                }
            }
        }
    }

    func openLogs() {
        NSWorkspace.shared.open(logDirectory)
    }

    /// The view a measuring run's display link follows.
    var measuredView: NSView {
        container
    }

    /// So that a measuring run's open phase survives clicks elsewhere, and no window covers the
    /// panel: a covered panel draws nothing.
    func pinForMeasuring() {
        if !model.mode.isPinned {
            togglePinned()
        }
    }

    // MARK: - Modes

    private func toggleStayOpen() {
        let wasPinned = model.mode.isPinned
        model.toggleStayOpen()
        applyMode()
        if wasPinned {
            returnUnderStatusItem()
        }
    }

    private func togglePinned() {
        let wasPinned = model.mode.isPinned
        model.togglePinned()
        applyMode()
        // Pinning starts where the panel is; unpinning returns it under the status item.
        if wasPinned && !model.mode.isPinned {
            returnUnderStatusItem()
        }
    }

    /// Light dismiss sits above app windows, Stay open is a normal window that others can
    /// cover, and Pin floats above app windows on every Space.
    private func applyMode() {
        switch model.mode {
        case .pinned:
            panel.level = .floating
            panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        case .stayOpen:
            panel.level = .normal
            panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .ignoresCycle]
        case .lightDismiss:
            panel.level = .statusBar
            panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .ignoresCycle]
        }
    }

    // Through the animator: `setFrame(_:display:animate:)` blocks the main thread while it runs,
    // which stalls the header buttons' morph.
    private func returnUnderStatusItem() {
        let frame = anchoredFrame()
        NSAnimationContext.runAnimationGroup { context in
            context.duration = reduceMotion ? 0 : Self.slideBack
            context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            panel.animator().setFrame(frame, display: true)
        }
    }

    /// The status item reaches its place in the menu bar in steps after a launch, and moves
    /// again when other items come and go, so a panel that is open and not pinned follows it. A
    /// panel that opened by itself right after launch could otherwise sit at the far left.
    private func statusItemMoved() {
        guard isShown, !model.mode.isPinned else {
            return
        }
        panel.setFrame(anchoredFrame(), display: true)
    }

    private var reduceMotion: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    // MARK: - Size and position

    /// Lays the content out before showing, so the first open already has its full height. The
    /// header first: the body's maximum depends on it.
    private func measureContent() {
        guard let headerHosting, let bodyHosting else {
            return
        }
        headerHosting.layoutSubtreeIfNeeded()
        let header = headerHosting.fittingSize.height
        if header > 0 {
            headerHeight = header
            layout.headerHeight = header
        }
        bodyHosting.layoutSubtreeIfNeeded()
        let body = bodyHosting.fittingSize.height
        if body > 0 {
            bodyHeight = body
        }
        contentHeight = headerHeight + bodyHeight
    }

    private func headerHeightChanged(_ height: CGFloat) {
        headerHeight = height
        layout.headerHeight = height
        contentHeightChanged(headerHeight + bodyHeight)
    }

    private func bodyHeightChanged(_ height: CGFloat) {
        bodyHeight = height
        contentHeightChanged(headerHeight + bodyHeight)
    }

    private func contentHeightChanged(_ height: CGFloat) {
        guard abs(height - contentHeight) > 0.5 else {
            return
        }
        contentHeight = height
        guard isShown else {
            return
        }

        // The top edge stays put. Through the animator, so it replaces an open animation still
        // running toward the old size. The content animates its own height and reports it
        // frame by frame, so the window only catches up quickly; a longer curve would restart
        // on every frame and trail behind.
        let frame = panel.frame
        let newHeight = min(height, layout.maxHeight)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = reduceMotion ? 0 : 0.1
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().setFrame(
                NSRect(x: frame.minX, y: frame.maxY - newHeight, width: frame.width,
                       height: newHeight),
                display: true)
        }
        panel.invalidateShadow()
    }

    private var statusScreen: NSScreen? {
        statusButton?.window?.screen ?? NSScreen.main
    }

    private func anchoredFrame() -> NSRect {
        let buttonRect = statusButtonScreenRect()
        let visible = statusScreen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let width = Tokens.Size.Panel.width
        let height = min(contentHeight, layout.maxHeight)

        let anchorX = buttonRect?.midX ?? visible.maxX
        let anchorY = min(buttonRect?.minY ?? visible.maxY, visible.maxY)
        let x = min(
            max(anchorX - width / 2, visible.minX + Self.edgeMargin),
            visible.maxX - Self.edgeMargin - width)
        let top = anchorY - Self.gap
        return NSRect(x: x, y: top - height, width: width, height: height)
    }

    /// The handoff's 640, or 70% of the screen's visible height when that is less.
    private func maxHeight(on screen: NSScreen?) -> CGFloat {
        let visibleHeight = screen?.visibleFrame.height ?? Tokens.Size.Panel.maxHeight
        return min(Tokens.Size.Panel.maxHeight, visibleHeight * 0.7)
    }

    private func statusButtonScreenRect() -> NSRect? {
        guard let button = statusButton, let window = button.window else {
            return nil
        }
        return window.convertToScreen(button.convert(button.bounds, to: nil))
    }

    private var isOverStatusItem: Bool {
        statusButtonScreenRect()?.contains(NSEvent.mouseLocation) ?? false
    }

    // MARK: - Light dismiss

    // Esc first turns Kill? back into Kill, then closes a light-dismiss panel.
    private func cancel() {
        if model.cancelConfirms() {
            return
        }
        if !model.mode.isStayOpen {
            close()
        }
    }

    func windowDidResignKey(_ notification: Notification) {
        // Kill? goes back to Kill when the panel loses focus, as it does on Windows.
        model.cancelConfirms()
        // A click on the status item closes the panel through toggle().
        if !model.mode.isStayOpen && !isOverStatusItem {
            close()
        }
    }

    private func installDismissMonitors() {
        removeDismissMonitors()
        clickMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.outsideClick() }
        }
        activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.cancel() }
        }
    }

    private func removeDismissMonitors() {
        if let clickMonitor {
            NSEvent.removeMonitor(clickMonitor)
        }
        if let activationObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(activationObserver)
        }
        clickMonitor = nil
        activationObserver = nil
    }

    // Clicks inside the status item's rect are left to toggle(); a click at the menu bar's top
    // edge falls outside it, which the reopen guard covers.
    private func outsideClick() {
        if !model.mode.isStayOpen && !isOverStatusItem {
            close(outsideClick: true)
        }
    }

    // MARK: - Setup

    private func installContent() {
        panel.delegate = self
        panel.onCancel = { [weak self] in self?.cancel() }
        model.onAnnounce = { AccessibilityNotification.Announcement($0).post() }
        model.onLinkDone = { [weak self] in self?.close() }

        let actions = PanelActions(
            toggleStayOpen: { [weak self] in self?.toggleStayOpen() },
            togglePinned: { [weak self] in self?.togglePinned() },
            openLogs: { [weak self] in self?.openLogs() },
            quit: { NSApp.terminate(nil) },
            startService: { [weak self] in self?.onStartService?() },
            updateService: { [weak self] in self?.onUpdateService?() },
            updateApp: { [weak self] in self?.onUpdateApp?() },
            setLaunchAtLogin: { [weak self] in self?.onSetLaunchAtLogin?($0) },
            openLoginItems: { [weak self] in self?.onOpenLoginItems?() },
            openNotificationSettings: { Notifier.openSettings() },
            openSettings: offersSettings ? { [weak self] in self?.onOpenSettings?() } : nil,
            chooseService: offersSettings ? { [weak self] in self?.onChooseService?() } : nil,
            scenarios: scenarios,
            showScenario: { [weak self] in self?.onShowScenario?($0) },
            testNotifications: offersTestNotifications
                ? { [weak self] in self?.onTestNotifications?() } : nil,
            headerHeightChanged: { [weak self] in self?.headerHeightChanged($0) },
            bodyHeightChanged: { [weak self] in self?.bodyHeightChanged($0) })
        // Natural heights, the header pinned to the top and the body under it: the panel's
        // height is set from them, never the reverse. Two hosting views, so the body's
        // animations can never move the header.
        let header = NSHostingView(rootView: PanelHeaderView(model: model, actions: actions))
        let body = NSHostingView(
            rootView: PanelView(model: model, layout: layout, actions: actions))
        for hosting in [header, body] as [NSView] {
            hosting.translatesAutoresizingMaskIntoConstraints = false
        }
        header.sizingOptions = [.intrinsicContentSize]
        body.sizingOptions = [.intrinsicContentSize]
        headerHosting = header
        bodyHosting = body
        followLook()
        statusMoveObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didMoveNotification, object: nil, queue: .main
        ) { [weak self] notification in
            let moved = (notification.object as AnyObject?).map(ObjectIdentifier.init)
            MainActor.assumeIsolated {
                guard let self, let window = self.statusButton?.window,
                    moved == ObjectIdentifier(window)
                else {
                    return
                }
                self.statusItemMoved()
            }
        }
    }

    // Re-arms itself after every change, since observation tracking fires once.
    private func followLook() {
        withObservationTracking {
            installFrame(PanelLook.current)
        } onChange: { [weak self] in
            Task { @MainActor in self?.followLook() }
        }
    }

    /// Moves the content into the frame `look` calls for: on launch, and live when Reduce
    /// Transparency changes.
    private func installFrame(_ look: PanelLook) {
        guard look != installedLook else {
            return
        }
        installedLook = look
        if let old = panel.contentView {
            PanelFrame.release(container, from: old)
        }
        let frame = PanelFrame.make(look, holding: container)
        panel.contentView = frame
        container.frame = frame.bounds
        // Once more after the new frame has drawn, which shapes the shadow.
        panel.invalidateShadow()
        Task { @MainActor [panel] in panel.invalidateShadow() }
    }

    // SwiftUI keeps updating and animating views in a window nobody sees, so a closed panel
    // holds none; they keep their state and catch up as it opens.
    private func attachContent() {
        guard let headerHosting, let bodyHosting, headerHosting.superview == nil else {
            return
        }
        for hosting in [headerHosting, bodyHosting] as [NSView] {
            container.addSubview(hosting)
            NSLayoutConstraint.activate([
                hosting.leadingAnchor.constraint(equalTo: container.leadingAnchor),
                hosting.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            ])
        }
        NSLayoutConstraint.activate([
            headerHosting.topAnchor.constraint(equalTo: container.topAnchor),
            bodyHosting.topAnchor.constraint(equalTo: headerHosting.bottomAnchor),
        ])
    }

    private func detachContent() {
        headerHosting?.removeFromSuperview()
        bodyHosting?.removeFromSuperview()
    }

    /// Lays the content out once with the first live data, since the first layout takes over
    /// 100 ms and the first open should not.
    func prepareOnce() {
        guard !isPrepared else {
            return
        }
        isPrepared = true
        guard !isShown else {
            return
        }
        attachContent()
        measureContent()
        detachContent()
    }
}
