import AppKit
import Observation
import SwiftUI

// Every Liquid Glass call and its macOS 14 and 15 fallback live in this file, with the Reduce
// Transparency switch. Views ask it which look to draw and never check `#available` themselves,
// so dropping macOS 14 and 15 later changes only this file. API names follow the M0.2 table.

/// The look the panel and its header buttons draw.
enum PanelLook: Equatable {
    /// Liquid Glass, macOS 26 and newer.
    case glass

    /// `NSVisualEffectView` with the `.popover` material, macOS 14 and 15.
    case material

    /// Reduce Transparency: the window background color and the fallback buttons.
    case opaque

    /// The look for this OS and the current Reduce Transparency setting. Reading it in a view's
    /// body, or inside `withObservationTracking`, follows the setting.
    @MainActor
    static var current: PanelLook {
        if Transparency.shared.isReduced {
            return .opaque
        }
        return hasGlass ? .glass : .material
    }

    /// The panel's corner radius: concentric with the cards on glass, the fallback otherwise.
    static var cornerRadius: CGFloat {
        hasGlass ? Tokens.Radius.panel : Tokens.Radius.fallbackPanel
    }

    /// The corner radius of the cards inside the panel, switched as ``cornerRadius`` is.
    static var cardRadius: CGFloat {
        hasGlass ? Tokens.Radius.card : Tokens.Radius.fallbackCard
    }

    private static var hasGlass: Bool {
        if #available(macOS 26, *) {
            return true
        }
        return false
    }
}

/// System Settings › Accessibility › Display › Reduce Transparency, kept current. The panel's
/// AppKit frame cannot read SwiftUI's environment, so frame and views share this one source.
@MainActor
@Observable
final class Transparency {
    static let shared = Transparency()

    private(set) var isReduced = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency

    private init() {
        _ = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
    }

    // The notification also fires for Reduce Motion and Increase Contrast; setting an unchanged
    // value would still redraw every view that reads it.
    private func refresh() {
        let value = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        if value != isReduced {
            isReduced = value
        }
    }
}

// MARK: - Panel frame

/// The panel's frame view, which is the window's content view and holds the panel's content.
@MainActor
enum PanelFrame {
    /// A frame for `look` holding `content`. Set the content's frame to the frame's bounds once
    /// the frame is the window's content view.
    static func make(_ look: PanelLook, holding content: NSView) -> NSView {
        // The glass view turns this off on its content view, and the other frames size their
        // content by its autoresizing mask: a content view that keeps it off after a live swap
        // stays at the glass view's inset width.
        content.translatesAutoresizingMaskIntoConstraints = true
        content.autoresizingMask = [.width, .height]
        switch look {
        case .glass:
            if #available(macOS 26, *) {
                return clippedGlass(holding: content)
            }
            return material(holding: content)
        case .material:
            return material(holding: content)
        case .opaque:
            let frame = OpaqueFrameView(radius: PanelLook.cornerRadius)
            frame.addSubview(content)
            return frame
        }
    }

    /// Takes `content` out of `frame`, a frame `make` built, so it can go into the next one.
    static func release(_ content: NSView, from frame: NSView) {
        if #available(macOS 26, *),
            let glass = (frame as? NSGlassEffectView)
                ?? (frame.subviews.first as? NSGlassEffectView)
        {
            glass.contentView = nil
        }
        content.removeFromSuperview()
    }

    // Unclipped glass paints a faint haze into the square corners outside its rounded shape,
    // and the window shadow follows it: a dark rim showed outside the corners on the first open
    // after a launch (M0.2). The continuous curve matches the glass's own edge.
    @available(macOS 26, *)
    private static func clippedGlass(holding content: NSView) -> NSView {
        let glass = NSGlassEffectView()
        glass.cornerRadius = Tokens.Radius.panel
        glass.contentView = content
        let clip = RoundedClipView(radius: Tokens.Radius.panel)
        glass.frame = clip.bounds
        glass.autoresizingMask = [.width, .height]
        clip.addSubview(glass)
        return clip
    }

    private static func material(holding content: NSView) -> NSView {
        let effect = NSVisualEffectView()
        effect.material = .popover
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.maskImage = roundedMask(radius: Tokens.Radius.fallbackPanel)
        effect.addSubview(content)
        return effect
    }

    private static func roundedMask(radius: CGFloat) -> NSImage {
        let edge = radius * 2 + 1
        let image = NSImage(size: NSSize(width: edge, height: edge), flipped: false) { rect in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
            return true
        }
        image.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
        image.resizingMode = .stretch
        return image
    }
}

/// A view that clips what it holds to a rounded rectangle with continuous corners.
private class RoundedClipView: NSView {
    init(radius: CGFloat) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = radius
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true
    }

    required init?(coder: NSCoder) {
        return nil
    }
}

/// The frame under Reduce Transparency: the window background color, with an edge under Increase
/// Contrast. Redrawn when the appearance changes, which turning Increase Contrast on or off does.
private final class OpaqueFrameView: RoundedClipView {
    override var wantsUpdateLayer: Bool {
        true
    }

    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
            layer?.borderColor = NSColor(Tokens.Border.card).cgColor
        }
        let isHighContrast = [
            NSAppearance.Name.accessibilityHighContrastAqua, .accessibilityHighContrastDarkAqua,
        ].contains(
            effectiveAppearance.bestMatch(from: [
                .aqua, .darkAqua, .accessibilityHighContrastAqua,
                .accessibilityHighContrastDarkAqua,
            ]))
        layer?.borderWidth = isHighContrast ? Tokens.Size.Border.hc : 0
    }
}

// MARK: - Header buttons

extension View {
    /// The look of a header button: a 28 pt circle of interactive glass, tinted with the accent
    /// while on, or the fallback's 28 pt square. Apply it to a `Button` whose label is a symbol.
    func headerButtonLook(isOn: Bool) -> some View {
        modifier(HeaderButtonLook(isOn: isOn))
    }
}

private struct HeaderButtonLook: ViewModifier {
    let isOn: Bool

    func body(content: Content) -> some View {
        if #available(macOS 26, *) {
            if PanelLook.current == .glass {
                // The glass goes around the button, not into its style: `glassEffectID` and the
                // container find it there, as in the probe Mehran checked.
                let glass = isOn ? Glass.regular.tint(.accentColor) : Glass.regular
                content
                    .buttonStyle(GlassLabelStyle(isOn: isOn))
                    // Apart from the button, or the ring would vanish into its accent while on.
                    .contentShape(.focusEffect, Circle().inset(by: -Tokens.Size.Focus.gap))
                    .glassEffect(glass.interactive(), in: Circle())
            } else {
                content.buttonStyle(FallbackButtonStyle(isOn: isOn))
            }
        } else {
            content.buttonStyle(FallbackButtonStyle(isOn: isOn))
        }
    }
}

/// The label of a glass button; the glass itself draws the circle and the press.
private struct GlassLabelStyle: ButtonStyle {
    let isOn: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(isOn ? Tokens.Fg.onAccent : Color.primary)
            .frame(width: Tokens.Size.Button.header, height: Tokens.Size.Button.header)
            .contentShape(Circle())
    }
}

/// The FinalFallbackContrast board's header button: a 28 pt square with radius 6, the control
/// fill and a hairline edge, or the accent while on. `tokens.json` has no fallback button
/// radius, so the board's value lives here.
private struct FallbackButtonStyle: ButtonStyle {
    private static let radius: CGFloat = 6

    let isOn: Bool

    @Environment(\.colorSchemeContrast) private var contrast

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
        let isHighContrast = contrast == .increased
        let edge = isHighContrast ? Tokens.Border.card : Color(nsColor: .separatorColor)
        configuration.label
            .foregroundStyle(isOn ? Tokens.Fg.onAccent : Color.primary)
            .frame(width: Tokens.Size.Button.header, height: Tokens.Size.Button.header)
            .background(
                shape
                    .fill(isOn ? Color.accentColor : Color(nsColor: .controlColor))
                    .brightness(configuration.isPressed ? -0.08 : 0)
                    .shadow(color: .black.opacity(isOn ? 0 : 0.08), radius: 0.5, y: 1))
            .overlay(
                shape.strokeBorder(
                    isOn ? Color.clear : edge,
                    lineWidth: isHighContrast ? Tokens.Size.Border.hc : 0.5))
            .contentShape(shape)
            .contentShape(.focusEffect, shape.inset(by: -Tokens.Size.Focus.gap))
    }
}

/// The header's three buttons: Pin, shown only while `showsPin`, then Stay open and More
/// options. On glass they share one container, so they merge into one layer and Pin morphs
/// out of Stay open; otherwise Pin's width reveals it, as before the redesign.
struct HeaderButtonRow<Pin: View, StayOpen: View, More: View>: View {
    let showsPin: Bool
    let pin: Pin
    let stayOpen: StayOpen
    let more: More

    init(
        showsPin: Bool,
        @ViewBuilder pin: () -> Pin,
        @ViewBuilder stayOpen: () -> StayOpen,
        @ViewBuilder more: () -> More
    ) {
        self.showsPin = showsPin
        self.pin = pin()
        self.stayOpen = stayOpen()
        self.more = more()
    }

    var body: some View {
        if #available(macOS 26, *) {
            if PanelLook.current == .glass {
                GlassRow(showsPin: showsPin, pin: pin, stayOpen: stayOpen, more: more)
            } else {
                FallbackRow(showsPin: showsPin, pin: pin, stayOpen: stayOpen, more: more)
            }
        } else {
            FallbackRow(showsPin: showsPin, pin: pin, stayOpen: stayOpen, more: more)
        }
    }
}

private enum HeaderGlassID: Hashable, Sendable {
    case pin
    case stayOpen
    case more
}

@available(macOS 26, *)
private struct GlassRow<Pin: View, StayOpen: View, More: View>: View {
    let showsPin: Bool
    let pin: Pin
    let stayOpen: StayOpen
    let more: More

    @Namespace private var space
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GlassEffectContainer(spacing: Tokens.buttonGap) {
            HStack(spacing: Tokens.buttonGap) {
                // Absent rather than hidden while Stay open is off, so assistive tech skips it.
                if showsPin {
                    pin
                        .glassEffectID(HeaderGlassID.pin, in: space)
                        .glassEffectTransition(.matchedGeometry)
                }
                stayOpen
                    .glassEffectID(HeaderGlassID.stayOpen, in: space)
                more
                    .glassEffectID(HeaderGlassID.more, in: space)
            }
        }
        .animation(reduceMotion ? nil : .bouncy, value: showsPin)
    }
}

private struct FallbackRow<Pin: View, StayOpen: View, More: View>: View {
    let showsPin: Bool
    let pin: Pin
    let stayOpen: StayOpen
    let more: More

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 0) {
            pin
                // The gap after Pin is part of its reveal, so it closes with the button.
                .padding(.trailing, Tokens.buttonGap)
                .frame(
                    width: showsPin ? Tokens.Size.Button.header + Tokens.buttonGap : 0,
                    alignment: .leading)
                .clippedAroundFocusRing()
                .opacity(showsPin ? 1 : 0)
                .disabled(!showsPin)
                .accessibilityHidden(!showsPin)
            stayOpen
            more
                .padding(.leading, Tokens.buttonGap)
        }
        .animation(reduceMotion ? nil : Tokens.Motion.reveal, value: showsPin)
    }
}
