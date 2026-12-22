import AppKit
import SwiftUI

/// The one Settings window for the app's lifetime: an `NSWindow` around a sidebar of the pages
/// (design/macos/DESIGN.md D021). Closing hides it (design/settings/DESIGN.md D14), so the page,
/// its scroll and unsaved edits survive; values are fetched again on every show. The window
/// remembers its size and place.
///
/// While it is open the app shows in the Dock and Cmd-Tab, then goes back to a menu bar app
/// (design/settings/DESIGN.md R4).
@MainActor
final class SettingsWindowController: NSObject, NSWindowDelegate {
    private static let frameName = "Settings"

    // The corner the window with toolbar tabs saved; it fitted each page and kept no size.
    private static let tabbedTopLeftKey = "SettingsWindowTopLeft"

    // The window on the design's Settings boards.
    private static let firstSize = NSSize(width: 720, height: 520)

    private let model: SettingsWindowModel
    private let window: NSWindow

    init(model: SettingsWindowModel) {
        self.model = model
        window = NSWindow(
            contentRect: NSRect(origin: .zero, size: Self.firstSize),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false)
        super.init()
        // The controller keeps the window; closing must only hide it.
        window.isReleasedWhenClosed = false
        window.delegate = self
        model.window = window

        let titleBarHeight = window.frame.height - window.contentLayoutRect.height
        let host = NSHostingController(
            rootView: SettingsWindowView(model: model, titleBarHeight: titleBarHeight))
        host.sizingOptions = [.minSize]
        // The page's title becomes the window's.
        host.sceneBridgingOptions = [.title, .toolbars]
        window.contentViewController = host
        place()
    }

    var isOpen: Bool {
        window.isVisible
    }

    /// Brings the one window to the front with keyboard focus, on `pageId` or the page shown
    /// last.
    func show(page pageId: String? = nil) {
        if let pageId {
            model.selectPage(pageId)
        }
        if NSApp.activationPolicy() != .regular {
            NSApp.setActivationPolicy(.regular)
        }
        if window.isMiniaturized {
            window.deminiaturize(nil)
        }
        let wasVisible = window.isVisible
        window.makeKeyAndOrderFront(nil)
        // The activation policy change takes effect on the next run-loop turn; activating in the
        // same turn can leave the window behind other apps on the first open.
        Task { @MainActor in
            NSApp.activate()
        }
        if !wasVisible {
            model.setVisible(true)
        }
    }

    // MARK: NSWindowDelegate

    func windowWillClose(_ notification: Notification) {
        // Closing with a dialog open cancels the dialog.
        if let sheet = window.attachedSheet {
            window.endSheet(sheet, returnCode: .cancel)
        }
        model.setVisible(false)
        // Switching back while the window is still on screen can hide it with the app; do it
        // after the close finishes.
        // A reopen before then keeps the Dock icon.
        Task { @MainActor [window] in
            if !window.isVisible {
                NSApp.setActivationPolicy(.accessory)
            }
        }
    }

    func windowDidBecomeKey(_ notification: Notification) {
        model.focused()
    }

    // MARK: Private

    // The saved frame, else the tabbed window's corner with the first size, else centred. AppKit
    // moves a window that would show off screen back onto one.
    private func place() {
        window.setContentSize(Self.firstSize)
        if !window.setFrameUsingName(Self.frameName) {
            if let saved = UserDefaults.standard.string(forKey: Self.tabbedTopLeftKey) {
                window.setFrameTopLeftPoint(NSPointFromString(saved))
            } else {
                window.center()
            }
        }
        window.setFrameAutosaveName(Self.frameName)
    }
}
