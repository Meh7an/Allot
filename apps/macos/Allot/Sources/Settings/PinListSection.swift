import AllotKit
import SwiftUI

/// The Pinned jobs card of the Resize group: one row per pinned job with its command, its
/// project, an editable number of cores and Remove. Every change writes the whole list at once;
/// there is no Add, since a pin comes from answering a resize.
struct PinListSection: View {
    let window: SettingsWindowModel
    let pins: PinListModel

    var body: some View {
        let editable = !window.session.readOnly
        let rows = pins.rows
        SettingsSection(title: pins.label, help: pins.spec.help) {
            if rows.isEmpty {
                Text(PinsText.empty)
                    .font(SettingsFont.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.vertical, 6)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows.indices, id: \.self) { index in
                        if index > 0 {
                            Divider()
                        }
                        PinRowView(window: window, pins: pins, row: rows[index])
                    }
                }
                .disabled(!editable)
                .accessibilityElement(children: .contain)
                .accessibilityLabel(pins.label)
            }
            if let issue = pins.issue {
                IssueLine(text: issueText(issue, number: window.number))
                    .padding(.vertical, 6)
            }
        }
    }
}

private struct PinRowView: View {
    let window: SettingsWindowModel
    let pins: PinListModel
    let row: PinRow

    var body: some View {
        let issue = pins.coresIssue(row.job)
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.command)
                        .font(SettingsFont.mono)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if !row.project.isEmpty {
                        Text(row.project)
                            .font(SettingsFont.callout)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                .accessibilityHidden(true)
                Spacer(minLength: 8)
                HStack(spacing: 6) {
                    PinCoresField(pins: pins, row: row)
                    Stepper(row.command, onIncrement: { step(1) }, onDecrement: { step(-1) })
                        .labelsHidden()
                        .accessibilityLabel("Cores stepper for \(row.command)")
                    Text("cores")
                        .font(SettingsFont.body)
                        .accessibilityHidden(true)
                }
                Button("Remove") {
                    pins.remove(row.job)
                }
                .accessibilityLabel(PinsText.removeName(row.command))
            }
            if let issue {
                IssueLine(text: issueText(issue, number: window.number))
            }
        }
        .padding(.vertical, 6)
        // The full job, with its working directory, for a row that shows only the folder.
        .help(row.job)
        .accessibilityElement(children: .contain)
    }

    private func step(_ delta: Double) {
        pins.setCores(row.job, row.cores + delta)
    }
}

/// A pin's cores: committed on Return and on leaving the box, never per keystroke; Escape brings
/// back the saved number.
private struct PinCoresField: View {
    let pins: PinListModel
    let row: PinRow

    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField("Cores for \(row.command)", text: $text)
            .labelsHidden()
            .font(SettingsFont.body)
            .multilineTextAlignment(.trailing)
            .frame(width: 64 * SettingsFont.scale)
            .focused($focused)
            .onSubmit { commit() }
            .onExitCommand {
                text = shownText
                pins.setCores(row.job, row.cores)
            }
            .onChange(of: focused) {
                if !focused {
                    commit()
                }
            }
            .onChange(of: row.cores) {
                // A number the user typed that cannot be saved stays as typed.
                if !focused && pins.coresIssue(row.job) == nil {
                    text = shownText
                }
            }
            .onAppear {
                text = shownText
            }
            .accessibilityLabel("Cores for \(row.command)")
    }

    private var shownText: String {
        NumberText.format(row.cores)
    }

    private func commit() {
        guard text != shownText else {
            return
        }
        pins.setCores(row.job, NumberText.parse(text) ?? .nan)
        if pins.coresIssue(row.job) == nil {
            text = shownText
        }
    }
}

/// An error line in a row's style: the icon, then the sentence in red.
private struct IssueLine: View {
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            Image(systemName: "exclamationmark.circle.fill")
                .accessibilityHidden(true)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(SettingsFont.callout)
        .foregroundStyle(.red)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Error: \(text)")
    }
}
