import AllotKit
import AppKit
import SwiftUI

/// The red banner while the service is down, with Start Service, and the "Last known" caption
/// over the dimmed cards; an accent one while it runs and the app carries a newer service.
struct ServiceBannerView: View {
    let banner: ServiceBanner
    let startService: () -> Void
    let updateService: () -> Void

    var body: some View {
        let isNotice = banner.tone == .notice
        let symbol = isNotice ? "arrow.down.circle.fill" : "exclamationmark.circle.fill"
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 8) {
                Image(systemName: symbol)
                    .font(.system(size: 16))
                    .foregroundStyle(isNotice ? Color.accentColor : Tokens.Status.danger)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(banner.text)
                        .font(Tokens.Font.Panel.action)
                    if !banner.problem.isEmpty {
                        Text(banner.problem)
                            .font(Tokens.Font.Panel.small)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .foregroundStyle(isNotice ? Color.primary : Tokens.Banner.dangerFg)
                .frame(maxWidth: .infinity, alignment: .leading)
                switch banner.button {
                case .start:
                    Button("Start Service", action: startService)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.regular)
                case .update, .install:
                    Button(banner.button == .install ? "Install Service" : "Update Service",
                           action: updateService)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.regular)
                case .starting, .updating:
                    Button(banner.button == .updating ? "Updating…" : "Starting…") {}
                        .buttonStyle(.borderedProminent)
                        .controlSize(.regular)
                        .disabled(true)
                case .none:
                    EmptyView()
                }
            }
            .padding(EdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 6))
            .background(
                RoundedRectangle(cornerRadius: 6)
                    .fill(isNotice ? Tokens.noticeFill : Tokens.Banner.dangerBg))
            .overlay(
                RoundedRectangle(cornerRadius: 6).strokeBorder(
                    isNotice ? Tokens.noticeBorder : Tokens.Banner.dangerBorder, lineWidth: 1))
            .accessibilityElement(children: .contain)
            if !banner.caption.isEmpty {
                Text(banner.caption)
                    .font(Tokens.Font.Panel.small)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
            }
        }
    }
}

/// The banner while a newer app is out, installing, or did not install: accent, or red with
/// Try again and what a hand-over offers after a failure.
struct UpdateBannerView: View {
    let view: AppUpdateView
    let updateApp: () -> Void

    var body: some View {
        let failed = view.failed
        let symbol = failed ? "exclamationmark.circle.fill" : "arrow.down.circle.fill"
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 8) {
                Image(systemName: symbol)
                    .font(.system(size: 16))
                    .foregroundStyle(failed ? Tokens.Status.danger : Color.accentColor)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(view.title)
                        .font(Tokens.Font.Panel.action)
                    if !view.detail.isEmpty {
                        Text(view.detail)
                            .font(Tokens.Font.Panel.small)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .foregroundStyle(failed ? Tokens.Banner.dangerFg : Color.primary)
                .frame(maxWidth: .infinity, alignment: .leading)
                if !view.updateButton.isEmpty {
                    Button(view.updateButton, action: updateApp)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.regular)
                        .disabled(!view.canUpdate)
                }
            }
            if let handOver = view.handOver {
                HandOverButtons(handOver: handOver)
            }
        }
        .padding(EdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 6))
        .background(
            RoundedRectangle(cornerRadius: 6)
                .fill(failed ? Tokens.Banner.dangerBg : Tokens.noticeFill))
        .overlay(
            RoundedRectangle(cornerRadius: 6).strokeBorder(
                failed ? Tokens.Banner.dangerBorder : Tokens.noticeBorder, lineWidth: 1))
        .accessibilityElement(children: .contain)
    }
}

/// What finishes an update macOS refused: the verified new app in Finder, the release's page,
/// and App Management when that is what refused.
struct HandOverButtons: View {
    private static let appManagement =
        "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles"

    let handOver: HandOver

    var body: some View {
        HStack(spacing: 8) {
            Button("Show in Finder") {
                NSWorkspace.shared.activateFileViewerSelecting([handOver.app])
            }
            Button("Release Page") {
                NSWorkspace.shared.open(handOver.page)
            }
            if handOver.appManagement {
                Button("App Management") {
                    if let url = URL(string: Self.appManagement) {
                        NSWorkspace.shared.open(url)
                    }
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
        VStack(alignment: .leading, spacing: 8) {
            Text(WelcomeCard.title)
                .font(Tokens.Font.Panel.summary)
                .accessibilityAddTraits(.isHeader)
            Text(WelcomeCard.body)
                .font(Tokens.Font.Panel.detail)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 2) {
                // The state word sits before the switch, as on Windows.
                HStack(spacing: 8) {
                    Text("Launch at login")
                        .font(Tokens.Font.Panel.detail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(card.login.isOn ? "On" : "Off")
                        .font(Tokens.Font.Panel.detail)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                    Toggle("Launch at login", isOn: Binding(
                        get: { card.login.isOn },
                        set: { setLaunchAtLogin($0) }))
                        .labelsHidden()
                        .toggleStyle(.switch)
                        .controlSize(.small)
                        .disabled(!card.login.canToggle)
                }
                .padding(.top, 8)
                if card.login == .needsApproval {
                    HStack(spacing: 4) {
                        Text(card.login.hint)
                        Button("Open Login Items", action: openLoginItems)
                            .buttonStyle(.link)
                    }
                    .font(Tokens.Font.Panel.small)
                    .foregroundStyle(.secondary)
                } else if !card.login.hint.isEmpty {
                    Text(card.login.hint)
                        .font(Tokens.Font.Panel.small)
                        .foregroundStyle(.secondary)
                }
            }
            .frame(minHeight: 40)
            .overlay(alignment: .top) {
                Rectangle().fill(Tokens.Border.separator).frame(height: 1)
            }
            if card.notificationsOff {
                HStack(spacing: 4) {
                    Text("Notifications are \(NotificationPermission.offHint.lowercased())")
                    Button("Open Notification Settings", action: openNotificationSettings)
                        .buttonStyle(.link)
                }
                .font(Tokens.Font.Panel.small)
                .foregroundStyle(.secondary)
            }
            HStack {
                Spacer()
                Button("Done", action: done)
                    .buttonStyle(.bordered)
                    .controlSize(.regular)
            }
        }
        .padding(12)
        .cardFrame()
        .accessibilityElement(children: .contain)
    }
}
