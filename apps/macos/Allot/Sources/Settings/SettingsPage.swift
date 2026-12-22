import AllotKit
import SwiftUI

/// The page picked in the Settings sidebar: its banners, its groups in a grouped `Form`, the
/// notice, and the save status in the bottom bar. The window's title bar carries its title.
struct SettingsPage: View {
    let model: SettingsWindowModel
    let pageId: String

    var body: some View {
        let banners = SettingsBanners.banners(
            model.session, pageId: pageId, port: model.port, number: model.number,
            update: model.panel.serviceUpdate)
        VStack(spacing: 0) {
            if !banners.isEmpty {
                VStack(spacing: Tokens.Space.s8) {
                    ForEach(Array(banners.enumerated()), id: \.offset) { _, banner in
                        BannerView(banner: banner, run: model.run)
                    }
                }
                .padding(EdgeInsets(top: 16, leading: 20, bottom: 0, trailing: 20))
            }
            Form {
                content
            }
            .formStyle(.grouped)
            // A grouped form draws a text box as plain text until it is clicked.
            .textFieldStyle(.roundedBorder)
            .overlay(alignment: .bottom) {
                if let notice = model.notice {
                    NoticeView(notice: notice, undo: model.undoNotice)
                        .padding(EdgeInsets(top: 0, leading: 20, bottom: 12, trailing: 20))
                }
            }
            Divider()
            // Read when focus reaches it; changes are not spoken (the window's announcer speaks
            // only errors and outcomes).
            Text(model.saveStatus)
                .font(Tokens.Font.Settings.callout)
                .foregroundStyle(Tokens.Fg.muted)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(EdgeInsets(top: 8, leading: 20, bottom: 8, trailing: 20))
        }
        .font(Tokens.Font.Settings.body)
    }

    @ViewBuilder private var content: some View {
        if pageId == SettingsBanners.panelPage {
            PanelPage(model: model)
        } else {
            AllotdPage(model: model, pageId: pageId)
        }
    }
}

/// A lasting state at the top of a page (DESIGN.md D13).
private struct BannerView: View {
    let banner: SettingsBanner
    let run: @MainActor (BannerAction) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(tint)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 8) {
                Text(banner.message)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityLabel("\(severityName): \(banner.message)")
                HStack(spacing: 8) {
                    ForEach(Array(banner.actions.enumerated()), id: \.offset) { index, action in
                        if index == 0 {
                            Button(action.label) { run(action) }
                                .buttonStyle(.borderedProminent)
                        } else {
                            Button(action.label) { run(action) }
                        }
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(12)
        .background(tint.opacity(0.12), in: RoundedRectangle(cornerRadius: Tokens.Radius.banner))
        .accessibilityElement(children: .contain)
    }

    // The severity in words, since the icon and tint are not read.
    private var severityName: String {
        switch banner.severity {
        case .informational: "Information"
        case .warning: "Warning"
        case .error: "Error"
        }
    }

    private var symbol: String {
        switch banner.severity {
        case .informational: "info.circle.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .error: "xmark.octagon.fill"
        }
    }

    private var tint: Color {
        switch banner.severity {
        case .informational: .accentColor
        case .warning: Tokens.Status.waiting
        case .error: Tokens.Status.danger
        }
    }
}

/// A brief notice with Undo, closed after 10 s by the model. Page text scrolls behind it, so it is
/// a material and never glass (design/macos/DESIGN.md, Handoff).
private struct NoticeView: View {
    let notice: SettingsNotice
    let undo: @MainActor () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Text(notice.message)
                .font(Tokens.Font.Settings.body)
                .fixedSize(horizontal: false, vertical: true)
            if notice.undo != nil {
                Button("Undo") { undo() }
                    .accessibilityHint(notice.message)
            }
        }
        .padding(EdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 10))
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Tokens.Radius.banner))
        .shadow(radius: 4, y: 1)
        .accessibilityElement(children: .contain)
    }
}

/// A group of rows under its heading, ending in the group's live sentence (DESIGN.md D10). The
/// form draws each view of `content` as a row, with the lines between them.
struct SettingsSection<Content: View>: View {
    /// The heading of the page's part this group begins, such as Advanced.
    var part: String?
    let title: String
    var help = ""
    var live: String?
    @ViewBuilder let content: Content

    var body: some View {
        Section {
            content
            if let live, !live.isEmpty {
                Text(live)
                    .font(Tokens.Font.Settings.callout)
                    .foregroundStyle(Tokens.Fg.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } header: {
            VStack(alignment: .leading, spacing: Tokens.Space.s4) {
                if let part {
                    Text(part)
                        .font(Tokens.Font.Settings.title)
                        .padding(.bottom, Tokens.Space.s8)
                        .accessibilityAddTraits(.isHeader)
                }
                Text(title)
                    .font(Tokens.Font.Settings.headline)
                    .accessibilityAddTraits(.isHeader)
                if !help.isEmpty {
                    Text(help)
                        .font(Tokens.Font.Settings.callout)
                        .foregroundStyle(Tokens.Fg.muted)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

/// The Reset group at the end of a page: its buttons, disabled with "Nothing to reset" while
/// nothing differs from its default.
struct ResetSection: View {
    struct Item: Identifiable {
        let title: String
        let isEnabled: Bool
        let action: @MainActor () -> Void

        var id: String {
            title
        }
    }

    let items: [Item]

    var body: some View {
        SettingsSection(title: "Reset") {
            VStack(alignment: .leading, spacing: Tokens.Space.s6) {
                HStack(spacing: Tokens.Space.s8) {
                    ForEach(items) { item in
                        Button(item.title) { item.action() }
                            .disabled(!item.isEnabled)
                    }
                }
                if !items.contains(where: \.isEnabled) {
                    Text(SettingsText.nothingToReset)
                        .font(Tokens.Font.Settings.callout)
                        .foregroundStyle(Tokens.Fg.muted)
                }
            }
        }
    }
}
