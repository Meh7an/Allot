import AllotKit
import AppKit
import SwiftUI

private enum BannerTint {
    case danger
    case accent

    var symbol: String {
        switch self {
        case .danger: "exclamationmark.triangle.fill"
        case .accent: "arrow.down.circle"
        }
    }

    var symbolColour: Color {
        switch self {
        case .danger: Tokens.Banner.dangerFg
        case .accent: .accentColor
        }
    }

    var textColour: Color {
        switch self {
        case .danger: Tokens.Banner.dangerFg
        case .accent: Tokens.Fg.default
        }
    }

    var fill: Color {
        switch self {
        case .danger: Tokens.Banner.dangerBg
        case .accent: Tokens.noticeFill
        }
    }

    var border: Color {
        switch self {
        case .danger: Tokens.Banner.dangerBorder
        case .accent: Tokens.noticeBorder
        }
    }
}

/// A banner: its symbol, title and lines under it, a button at the right, and a footer below.
/// The tint lies over the card fill, since text must not sit on glass the user can set to clear
/// (Mehran, 2026-12-22).
private struct BannerBox<Action: View, Footer: View>: View {
    let tint: BannerTint
    let title: String

    /// Empty ones are left out.
    let lines: [String]

    @ViewBuilder let action: Action
    @ViewBuilder let footer: Footer

    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.banner)
        VStack(alignment: .leading, spacing: Tokens.Space.s8) {
            HStack(spacing: Tokens.Space.s8) {
                Image(systemName: tint.symbol)
                    .font(.system(size: 14))
                    .foregroundStyle(tint.symbolColour)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Tokens.Space.s2) {
                    Text(title)
                        .font(Tokens.Font.Panel.heading)
                    ForEach(lines.filter { !$0.isEmpty }, id: \.self) { line in
                        Text(line)
                            .font(Tokens.Font.Panel.small)
                    }
                }
                .monospacedDigit()
                .foregroundStyle(tint.textColour)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                action
            }
            footer
        }
        .padding(.vertical, Tokens.Space.s8)
        .padding(.horizontal, Tokens.Space.s10)
        .background {
            shape.fill(Tokens.Surface.card)
            shape.fill(tint.fill)
        }
        .overlay {
            shape.strokeBorder(
                tint.border, lineWidth: contrast == .increased ? Tokens.Size.Border.hc : 0.5)
        }
        .accessibilityElement(children: .contain)
    }
}

/// The red banner while the service is down, with Start Service and how old the last known cards
/// are; an accent one while it runs and the app carries a newer service.
struct ServiceBannerView: View {
    let banner: ServiceBanner
    let startService: () -> Void
    let updateService: () -> Void

    var body: some View {
        BannerBox(
            tint: banner.tone == .notice ? .accent : .danger, title: banner.text,
            lines: [banner.problem, banner.caption]
        ) {
            switch banner.button {
            case .start:
                Button("Start Service", action: startService)
                    .primaryButton()
            case .update, .install:
                Button(banner.button == .install ? "Install Service" : "Update Service",
                       action: updateService)
                    .primaryButton()
            case .starting, .updating:
                Button(banner.button == .updating ? "Updating…" : "Starting…") {}
                    .primaryButton()
                    .disabled(true)
            case .none:
                EmptyView()
            }
        } footer: {
            EmptyView()
        }
    }
}

/// The banner while a newer app is out, installing, or did not install: accent, or red with
/// Try again and what a hand-over offers after a failure.
struct UpdateBannerView: View {
    let view: AppUpdateView
    let updateApp: () -> Void

    var body: some View {
        BannerBox(
            tint: view.failed ? .danger : .accent, title: view.title, lines: [view.detail]
        ) {
            if !view.updateButton.isEmpty {
                Button(view.updateButton, action: updateApp)
                    .primaryButton()
                    .disabled(!view.canUpdate)
            }
        } footer: {
            if let handOver = view.handOver {
                HandOverButtons(handOver: handOver)
                    .cardTextButton()
            }
        }
    }
}

/// What finishes an update macOS refused: the verified new app in Finder, the release's page,
/// and App Management when that is what refused. Settings shows them too, so the look of the
/// buttons is the caller's.
struct HandOverButtons: View {
    private static let appManagement =
        "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles"

    let handOver: HandOver

    // Three buttons in a row are wider than the panel at the larger text sizes.
    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.Space.s8) {
                downloads
                appManagement
            }
            VStack(alignment: .leading, spacing: Tokens.Space.s8) {
                HStack(spacing: Tokens.Space.s8) {
                    downloads
                }
                appManagement
            }
        }
    }

    @ViewBuilder private var downloads: some View {
        Button("Show in Finder") {
            NSWorkspace.shared.activateFileViewerSelecting([handOver.app])
        }
        Button("Release Page") {
            NSWorkspace.shared.open(handOver.page)
        }
    }

    @ViewBuilder private var appManagement: some View {
        if handOver.appManagement {
            Button("App Management") {
                if let url = URL(string: Self.appManagement) {
                    NSWorkspace.shared.open(url)
                }
            }
        }
    }
}

/// The first-run card: the welcome text, Launch at login and Done.
struct WelcomeCardView: View {
    let card: WelcomeCard
    let setLaunchAtLogin: (Bool) -> Void
    let openLoginItems: () -> Void
    let openNotificationSettings: () -> Void
    let done: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.s8) {
            Text(WelcomeCard.title)
                .font(Tokens.Font.Panel.summary)
                .foregroundStyle(Tokens.Fg.default)
                .accessibilityAddTraits(.isHeader)
            Text(WelcomeCard.body)
                .font(Tokens.Font.Panel.detail)
                .foregroundStyle(Tokens.Fg.muted)
                .fixedSize(horizontal: false, vertical: true)
            Rectangle()
                .fill(Tokens.Border.separator)
                .frame(height: 0.5)
            launchAtLogin
            if card.login == .needsApproval {
                HintRow(
                    text: card.login.hint, button: "Open Login Items", action: openLoginItems)
            } else if !card.login.hint.isEmpty {
                Text(card.login.hint)
                    .font(Tokens.Font.Panel.small)
                    .foregroundStyle(Tokens.Fg.muted)
            }
            if card.notificationsOff {
                HintRow(
                    text: "Notifications are \(NotificationPermission.offHint.lowercased())",
                    button: "Open Notification Settings", action: openNotificationSettings)
            }
            Button("Done", action: done)
                .primaryButton()
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .padding(Tokens.Space.s12)
        .cardFrame()
        .accessibilityElement(children: .contain)
    }

    // The state word sits before the switch, as on Windows.
    private var launchAtLogin: some View {
        HStack(spacing: Tokens.Space.s8) {
            Text("Launch at login")
                .foregroundStyle(Tokens.Fg.default)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(card.login.isOn ? "On" : "Off")
                .foregroundStyle(Tokens.Fg.muted)
                .accessibilityHidden(true)
            Toggle("Launch at login", isOn: Binding(
                get: { card.login.isOn },
                set: { setLaunchAtLogin($0) }))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .disabled(!card.login.canToggle)
        }
        .font(Tokens.Font.Panel.detail)
        .frame(minHeight: Tokens.Size.Target.min)
    }
}

/// What is off in System Settings, with the button that opens it: beside the text, or under it
/// when both do not fit.
private struct HintRow: View {
    let text: String
    let button: String
    let action: () -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.Space.s8) {
                hint
                Spacer(minLength: 0)
                open
            }
            VStack(alignment: .leading, spacing: Tokens.Space.s4) {
                hint.fixedSize(horizontal: false, vertical: true)
                open
            }
        }
    }

    private var hint: some View {
        Text(text)
            .font(Tokens.Font.Panel.small)
            .foregroundStyle(Tokens.Fg.muted)
    }

    private var open: some View {
        Button(button, action: action)
            .cardTextButton()
    }
}
