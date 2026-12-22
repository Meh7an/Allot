import AllotKit
import SwiftUI

/// The Pinned jobs card of the Resize group: one row per pinned job with its command, its
/// project, its cores above its RAM to edit, and Remove. Every change writes the whole list at
/// once; there is no Add, since a pin comes from answering a resize.
struct PinListSection: View {
    let window: SettingsWindowModel
    let pins: PinListModel

    var body: some View {
        let editable = !window.session.readOnly
        let rows = pins.rows
        SettingsSection(title: pins.label, help: pins.spec.help) {
            if rows.isEmpty {
                Text(PinsText.empty)
                    .font(Tokens.Font.Settings.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    // By job, so a row keeps its text and unit when one above it goes.
                    ForEach(rows, id: \.job) { row in
                        if row.job != rows.first?.job {
                            Divider()
                        }
                        PinRowView(window: window, pins: pins, row: row)
                    }
                }
                .disabled(!editable)
                .accessibilityElement(children: .contain)
                .accessibilityLabel(pins.label)
            }
            if let issue = pins.issue {
                IssueLine(text: issueText(issue, number: window.number))
            }
        }
    }
}

private struct PinRowView: View {
    let window: SettingsWindowModel
    let pins: PinListModel
    let row: PinRow

    @State private var ramUnit: NumberUnit

    init(window: SettingsWindowModel, pins: PinListModel, row: PinRow) {
        self.window = window
        self.pins = pins
        self.row = row
        _ramUnit = State(initialValue: NumberUnit.pinnedRam(row.ramMb))
    }

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(row.command)
                    .font(Tokens.Font.Settings.bodyMono)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !row.project.isEmpty {
                    Text(row.project)
                        .font(Tokens.Font.Settings.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .accessibilityHidden(true)
            Spacer(minLength: 8)
            VStack(alignment: .leading, spacing: 4) {
                coresEditor
                if let issue = pins.coresIssue(row.job) {
                    IssueLine(text: issueText(issue, number: window.number))
                }
                if pins.hasRam {
                    ramEditor
                    if let issue = pins.ramIssue(row.job) {
                        IssueLine(text: issueText(issue, number: window.number))
                    } else if row.ramMb == nil {
                        Text(PinsText.coresOnly)
                            .font(Tokens.Font.Settings.callout)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            Button("Remove") {
                pins.remove(row.job)
            }
            .accessibilityLabel(PinsText.removeName(row.command))
        }
        .padding(.vertical, 6)
        // The full job, with its working directory, for a row that shows only the folder.
        .help(row.job)
        .accessibilityElement(children: .contain)
    }

    private var coresEditor: some View {
        HStack(spacing: 6) {
            PinNumberField(
                label: "Cores for \(row.command)",
                shown: { pins.row(row.job)?.cores },
                hasIssue: { pins.coresIssue(row.job) != nil },
                commit: { pins.setCores(row.job, $0 ?? .nan) })
            Stepper(row.command, onIncrement: { step(1) }, onDecrement: { step(-1) })
                .labelsHidden()
                .accessibilityLabel("Cores stepper for \(row.command)")
            Text("cores")
                .font(Tokens.Font.Settings.body)
                .accessibilityHidden(true)
        }
    }

    private var ramEditor: some View {
        HStack(spacing: 6) {
            PinNumberField(
                label: "RAM for \(row.command)",
                shown: { shownRam },
                hasIssue: { pins.ramIssue(row.job) != nil },
                commit: { pins.setRam(row.job, $0, in: ramUnit) })
            Picker("RAM unit for \(row.command)", selection: $ramUnit) {
                ForEach(NumberUnit.memory, id: \.name) { unit in
                    Text(unit.name).tag(unit)
                }
            }
            .labelsHidden()
            .fixedSize()
        }
    }

    private var shownRam: Double? {
        guard let megabytes = pins.row(row.job)?.ramMb else {
            return nil
        }
        return Double(megabytes) / ramUnit.factor
    }

    private func step(_ delta: Double) {
        pins.setCores(row.job, row.cores + delta)
    }
}

/// A number of a pin: committed on Return and on leaving the box, never per keystroke; Escape
/// brings back the saved number.
private struct PinNumberField: View {
    let label: String

    /// Reads the saved number in the box's unit; `nil` while there is none. A closure, since a
    /// commit changes it before this view is made again.
    let shown: @MainActor () -> Double?
    let hasIssue: @MainActor () -> Bool

    /// Takes the entered number; `nil` for an emptied box, not a number for text that is none.
    let commit: @MainActor (Double?) -> Void

    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField(label, text: $text)
            .labelsHidden()
            .font(Tokens.Font.Settings.body)
            .multilineTextAlignment(.trailing)
            .frame(width: 64 * Tokens.Font.scale)
            .focused($focused)
            .onSubmit { commitText() }
            .onExitCommand {
                commit(shown())
                text = shownText
            }
            .onChange(of: focused) {
                if !focused {
                    commitText()
                }
            }
            // Leaving the page removes the box before it loses focus.
            .onDisappear { commitText() }
            .onChange(of: shown()) {
                // A number the user typed that cannot be saved stays as typed.
                if !focused && !hasIssue() {
                    text = shownText
                }
            }
            .onAppear {
                text = shownText
            }
            .accessibilityLabel(label)
    }

    private var shownText: String {
        shown().map { NumberText.format($0) } ?? ""
    }

    private func commitText() {
        // Typing the saved number again still has to clear the issue of a bad one.
        guard text != shownText || hasIssue() else {
            return
        }
        let isEmpty = text.trimmingCharacters(in: .whitespaces).isEmpty
        commit(isEmpty ? nil : NumberText.parse(text) ?? .nan)
        if !hasIssue() {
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
        .font(Tokens.Font.Settings.callout)
        .foregroundStyle(.red)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Error: \(text)")
    }
}
