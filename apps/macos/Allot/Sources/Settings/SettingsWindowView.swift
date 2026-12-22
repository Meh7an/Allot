import AllotKit
import SwiftUI

/// The Settings window's content: the sidebar of the pages, then the page picked in it. The
/// system draws the sidebar, glass on macOS 26 and newer (design/macos/DESIGN.md D021).
struct SettingsWindowView: View {
    let model: SettingsWindowModel

    /// The title bar's height: SwiftUI leaves it out of a minimum height, the design does not.
    let titleBarHeight: CGFloat

    @State private var columns = NavigationSplitViewVisibility.all
    @FocusState private var sidebarFocused: Bool

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            List(selection: selection) {
                ForEach(SettingsWindowModel.pages, id: \.id) { page in
                    Label(page.label, systemImage: page.symbol)
                }
            }
            .focused($sidebarFocused)
            .toolbar(removing: .sidebarToggle)
            // Last: under another modifier the column ignores its width.
            .navigationSplitViewColumnWidth(Tokens.Size.Settings.sidebar)
        } detail: {
            SettingsPage(model: model, pageId: model.pageId)
                // A page of its own each time, so it opens at its top.
                .id(model.pageId)
                .navigationTitle(model.pageLabel)
        }
        .frame(
            minWidth: Tokens.Size.Settings.minWidth,
            minHeight: Tokens.Size.Settings.minHeight - titleBarHeight)
        // Swapping the page takes the focus from the list, and the arrow keys with it.
        .onChange(of: model.pageId) {
            sidebarFocused = true
        }
        // Dragging the divider to the edge still hides the sidebar, and nothing here would
        // bring it back.
        .onChange(of: columns) {
            if columns != .all {
                columns = .all
            }
        }
    }

    private var selection: Binding<String?> {
        Binding(
            get: { model.pageId },
            set: { id in
                if let id {
                    model.selectPage(id)
                }
            })
    }
}
