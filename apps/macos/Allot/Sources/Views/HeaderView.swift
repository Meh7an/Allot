import AllotKit
import AppKit
import SwiftUI

/// The header row: the mark, the summary, then Pin (only while Stay open is on), Stay open and
/// More options. While pinned, all of it but the buttons drags the panel.
struct HeaderView: View {
    let model: PanelModel
    let actions: PanelActions

    var body: some View {
        let mode = model.mode
        HStack(spacing: Tokens.Space.s8) {
            // No hit testing on the mark and the summary, so a drag there reaches the handle.
            HeaderGlyphView(glyph: model.snapshot.header.glyph)
                .allowsHitTesting(false)
            Text(model.snapshot.header.summary)
                .font(Tokens.Font.Panel.summary)
                .monospacedDigit()
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
                .allowsHitTesting(false)
            HeaderButtonRow(showsPin: mode.isStayOpen) {
                HeaderToggle(
                    symbol: mode.isPinned ? "pin.fill" : "pin",
                    label: mode.isPinned ? "Unpin" : "Pin",
                    isOn: mode.isPinned,
                    action: actions.togglePinned)
            } stayOpen: {
                HeaderToggle(
                    symbol: mode.isStayOpen ? "lock.fill" : "lock.open",
                    label: "Stay open",
                    isOn: mode.isStayOpen,
                    action: actions.toggleStayOpen)
            } more: {
                MoreOptionsButton(model: model, actions: actions)
            }
        }
        // The boards' panel padding plus the header's own 2 2 8 8.
        .padding(EdgeInsets(
            top: Tokens.Size.Panel.padding + Tokens.Space.s2,
            leading: Tokens.Size.Panel.padding + Tokens.Space.s8,
            bottom: Tokens.Space.s8,
            trailing: Tokens.Size.Panel.padding + Tokens.Space.s2))
        .background(DragHandle(isEnabled: mode.isPinned))
    }
}

/// The 16 pt glyph: the solid mark while a job runs, the dimmed mark when idle, and a red error
/// icon while the service is down.
private struct HeaderGlyphView: View {
    let glyph: HeaderGlyph

    var body: some View {
        Group {
            switch glyph {
            case .busy:
                AllotMark().fill(.primary)
            case .idle:
                AllotMark().fill(.primary).opacity(0.5)
            case .error:
                Image(systemName: "exclamationmark.circle.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(Tokens.Status.danger)
            }
        }
        .frame(width: 16, height: 16)
        .accessibilityHidden(true)
    }
}

private struct HeaderSymbol: View {
    let name: String

    var body: some View {
        Image(systemName: name)
            .font(.system(size: 13, weight: .medium))
    }
}

private struct HeaderToggle: View {
    let symbol: String
    let label: String
    let isOn: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HeaderSymbol(name: symbol)
        }
        .headerButtonLook(isOn: isOn)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityValue(isOn ? "On" : "Off")
        .accessibilityAddTraits(.isToggle)
    }
}

/// More options: a header button like the other two that opens a native menu under itself. A
/// SwiftUI `Menu` draws its own chrome inside the glass, which shifted its symbol (M0.2).
private struct MoreOptionsButton: View {
    let model: PanelModel
    let actions: PanelActions

    @State private var anchor = MenuAnchor()

    var body: some View {
        Button {
            guard let view = anchor.view else {
                return
            }
            // Read on the click, so the header's body never depends on the service status.
            let service = actions.chooseService == nil
                ? nil : ServiceMenu.item(for: model.serviceStatus)
            MoreOptionsMenu.show(actions: actions, service: service, under: view)
        } label: {
            HeaderSymbol(name: "ellipsis")
        }
        .headerButtonLook(isOn: false)
        .background(MenuAnchorView(anchor: anchor))
        .help("More options")
        .accessibilityLabel("More options")
    }
}

/// The AppKit view behind the More options button, which its menu opens under.
@MainActor
private final class MenuAnchor {
    weak var view: NSView?
}

private struct MenuAnchorView: NSViewRepresentable {
    let anchor: MenuAnchor

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        anchor.view = view
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        anchor.view = view
    }
}

/// More options, shrunk to DESIGN.md section 9: Settings…, Stop or Start Service, Open Logs and
/// Quit; Debug builds add the handoff scenarios and Test Notifications. Meters, Notifications,
/// Text Size and Launch at Login live on the Settings window's Panel page. No item has an
/// image, as macOS 27 menus show none.
@MainActor
private enum MoreOptionsMenu {
    private static let gap: CGFloat = 4
    private static let target = MenuTarget()

    /// - Parameter service: The service item, or `nil` where the menu has none.
    static func show(actions: PanelActions, service: ServiceMenuItem?, under view: NSView) {
        let menu = NSMenu()
        menu.autoenablesItems = false
        if let openSettings = actions.openSettings {
            menu.addItem(item(ServiceMenu.settingsTitle, key: ",", openSettings))
        }
        if let service, let chooseService = actions.chooseService {
            let serviceItem = item(service.title, chooseService)
            serviceItem.isEnabled = service.isEnabled
            menu.addItem(serviceItem)
        }
        menu.addItem(.separator())
        menu.addItem(item("Open Logs", actions.openLogs))
        if !actions.scenarios.isEmpty {
            let scenarios = NSMenu()
            for name in actions.scenarios {
                scenarios.addItem(item(name) { actions.showScenario(name) })
            }
            let scenarioItem = NSMenuItem(title: "Scenario", action: nil, keyEquivalent: "")
            scenarioItem.submenu = scenarios
            menu.addItem(scenarioItem)
        }
        if let testNotifications = actions.testNotifications {
            menu.addItem(item("Test Notifications", testNotifications))
        }
        menu.addItem(.separator())
        menu.addItem(item("Quit Allot", key: "q", actions.quit))
        let below = view.isFlipped ? view.bounds.maxY + gap : view.bounds.minY - gap
        _ = menu.popUp(positioning: nil, at: NSPoint(x: view.bounds.minX, y: below), in: view)
    }

    private static func item(
        _ title: String, key: String = "", _ action: @escaping () -> Void
    ) -> NSMenuItem {
        let item = NSMenuItem(
            title: title, action: #selector(MenuTarget.run(_:)), keyEquivalent: key)
        item.target = target
        item.representedObject = MenuAction(run: action)
        return item
    }
}

/// What a More options item does, carried by the item.
private final class MenuAction {
    let run: () -> Void

    init(run: @escaping () -> Void) {
        self.run = run
    }
}

/// The one target every More options item sends its action to.
@MainActor
private final class MenuTarget: NSObject {
    @objc func run(_ sender: NSMenuItem) {
        (sender.representedObject as? MenuAction)?.run()
    }
}
