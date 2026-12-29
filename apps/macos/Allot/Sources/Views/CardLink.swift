import AppKit
import SwiftUI

/// A card text that acts when clicked: the command brings its app forward, the project name
/// opens its folder. It looks like plain text until hovered, pressed or focused, when a 6 pt
/// tint shows behind it and the text turns full strength. Plain text keeps today's tooltip,
/// takes no focus and keeps the arrow cursor.
struct CardLink<Label: View>: View {
    let isLink: Bool

    /// What VoiceOver says: the full command or the folder name.
    let name: String

    /// The action, on the tooltip's second line and as VoiceOver's hint.
    let action: String

    /// The tooltip's first line: the full command or path.
    let tooltip: String

    /// The tint's room above and below the text: 2 pt on the card's row, 1 pt in the strip.
    let verticalInset: CGFloat

    let perform: () -> Void

    @ViewBuilder let label: (_ isHighlighted: Bool) -> Label

    @State private var isHovered = false
    @State private var pushedCursor = false
    @FocusState private var isFocused: Bool

    var body: some View {
        if isLink {
            Button(action: perform) {
                label(isHovered || isFocused)
            }
            .buttonStyle(
                CardLinkStyle(isHighlighted: isHovered || isFocused, verticalInset: verticalInset))
            .focused($isFocused)
            .onHover(perform: hover)
            .onDisappear {
                hover(false)
            }
            .onKeyPress(.return) {
                perform()
                return .handled
            }
            .help("\(tooltip)\n\(action)")
            .accessibilityLabel(name)
            .accessibilityHint(action)
        } else {
            label(false)
                .help(tooltip)
        }
    }

    // The panel never activates the app, so the cursor is pushed while the pointer is over the
    // link rather than set through cursor rects, which only the key app's windows get.
    private func hover(_ inside: Bool) {
        isHovered = inside
        if inside && !pushedCursor {
            NSCursor.pointingHand.push()
            pushedCursor = true
        } else if !inside && pushedCursor {
            NSCursor.pop()
            pushedCursor = false
        }
    }
}

/// The link's tint, drawn around the text with a negative margin so nothing moves.
private struct CardLinkStyle: ButtonStyle {
    private static let radius: CGFloat = 6
    // The tint reaches past the text by this much on each side, without moving it.
    private static let horizontalInset: CGFloat = 4
    private static let hover = Color(light: .black.opacity(0.07), dark: .white.opacity(0.10))
    private static let pressed = Color(light: .black.opacity(0.13), dark: .white.opacity(0.16))

    let isHighlighted: Bool
    let verticalInset: CGFloat

    @Environment(\.colorSchemeContrast) private var contrast

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
        let hasEdge = contrast == .increased && (isHighlighted || configuration.isPressed)
        configuration.label
            .padding(.horizontal, Self.horizontalInset)
            .padding(.vertical, verticalInset)
            .background(shape.fill(fill(isPressed: configuration.isPressed)))
            .overlay(
                shape.strokeBorder(
                    hasEdge ? Tokens.Border.card : .clear, lineWidth: Tokens.Size.Border.hc))
            .contentShape(shape)
            .contentShape(.focusEffect, shape)
            .padding(.horizontal, -Self.horizontalInset)
            .padding(.vertical, -verticalInset)
    }

    private func fill(isPressed: Bool) -> Color {
        if isPressed {
            return Self.pressed
        }
        return isHighlighted ? Self.hover : .clear
    }
}
