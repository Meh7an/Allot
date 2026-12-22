import AllotKit
import AppKit
import Observation
import SwiftUI

/// The design's tokens on macOS, hand-synced from `design/macos/tokens/`: `tokens.json` (light),
/// `tokens.dark.json` and `tokens.hc.json` (Increase Contrast, light). Names follow the DTCG
/// paths without the `semantic` prefix, so `semantic.status.running` is `Status.running` and a
/// design change maps line by line. `tokens.hc.json` has no dark values; Increase Contrast in
/// dark keeps the contrast pairs this file carried before the redesign (Mehran, 2026-12-22).
/// The accent is the user's System Settings accent (`Color.accentColor`), never a token.
enum Tokens {
    /// `color.*`: the primitives the semantic colors below refer to.
    enum Palette {
        static let ink900 = hex(0x1D1D1F)
        static let ink50 = hex(0xF2F2F2)
        static let gray600 = hex(0x5C5C60)
        static let gray500 = hex(0x6B6B6B)
        static let gray300 = hex(0xA8A8A8)
        static let grayFrozen = hex(0x8A8A8A)
        static let green800 = hex(0x005A00)
        static let green600 = hex(0x0A700A)
        static let green300 = hex(0x6CCB5F)
        static let amber900 = hex(0x6B4000)
        static let amber700 = hex(0x8A5300)
        static let amber200 = hex(0xFCE100)
        static let purple800 = hex(0x5A2D96)
        static let purple600 = hex(0x6F3FB0)
        static let purple200 = hex(0xC9A8F0)
        static let red900 = hex(0x8A1E14)
        static let red800 = hex(0xA01F12)
        static let red700 = hex(0xA32317)
        static let red650 = hex(0xB8281A)
        static let red600 = hex(0xC42B1C)
        static let red200 = hex(0xFF99A4)
        static let red100 = hex(0xFFB3BB)
        static let white = Color.white
        static let black = Color.black
    }

    /// `semantic.fg.*`
    enum Fg {
        static let `default` = Color(light: Palette.ink900, dark: Palette.ink50)
        static let muted = Color(
            light: Palette.gray600, dark: hex(0xAEAEB2),
            lightContrast: Palette.ink900, darkContrast: hex(0xC8C8C8))
        static let onAccent = Palette.white
        static let onDanger = Palette.white
    }

    /// `semantic.surface.*`
    enum Surface {
        static let card = Color(
            light: .white.opacity(0.72), dark: .white.opacity(0.07), lightContrast: Palette.white)
        static let cardSolid = Color(light: hex(0xECECEE), dark: hex(0x2C2C2E))
        static let strip = Color(light: .black.opacity(0.05), dark: .white.opacity(0.07))
        static let chip = Color(light: .black.opacity(0.07), dark: .white.opacity(0.10))
        static let tile = Color(light: .black.opacity(0.06), dark: .white.opacity(0.07))
        static let resources = Color(light: .white.opacity(0.55), dark: .white.opacity(0.05))
        static let settingsGroup = Color(light: Palette.white, dark: hex(0x2C2C2E))
        static let fallbackPanel = Color(
            light: hex(0xECECEE).opacity(0.92), dark: hex(0x2C2C2E).opacity(0.92))
    }

    /// `semantic.border.*`
    enum Border {
        static let card = Color(
            light: .black.opacity(0.10), dark: .black.opacity(0.40),
            lightContrast: Palette.ink900, darkContrast: .white.opacity(0.7))
        static let separator = Color(
            light: .black.opacity(0.10), dark: .white.opacity(0.08),
            lightContrast: .black.opacity(0.5), darkContrast: .white.opacity(0.5))
        static let queueTile = Color(
            light: .black.opacity(0.40), dark: .white.opacity(0.40),
            lightContrast: .black.opacity(0.7), darkContrast: .white.opacity(0.7))
        static let chipOutline = Color(light: .black.opacity(0.28), dark: .white.opacity(0.32))
    }

    /// `semantic.track`
    static let track = Color(
        light: .black.opacity(0.08), dark: .white.opacity(0.08),
        lightContrast: .black.opacity(0.3), darkContrast: .white.opacity(0.3))

    /// `semantic.hatch.*`: the headroom leases can't take, in the Resources card's bars.
    enum Hatch {
        static let line = Color(
            light: .black.opacity(0.22), dark: .white.opacity(0.22),
            lightContrast: .black.opacity(0.6), darkContrast: .white.opacity(0.6))
        static let back = Color(light: .black.opacity(0.05), dark: .white.opacity(0.05))
    }

    /// `semantic.meter.*`
    enum Meter {
        static let fill = Color(light: Palette.ink900, dark: Palette.ink50)
        static let drive = Color(light: Palette.gray500, dark: Palette.gray300)

        /// The reserved tick's ring, in the surface color.
        static let tickRing = Color(light: Palette.white, dark: hex(0x2C2C2C))
    }

    /// `semantic.status.*`: the state layer, which never uses the accent.
    enum Status {
        static let running = Color(
            light: Palette.green600, dark: Palette.green300, lightContrast: Palette.green800)
        static let waiting = Color(
            light: Palette.amber700, dark: Palette.amber200, lightContrast: Palette.amber900)
        static let benchmark = Color(
            light: Palette.purple600, dark: Palette.purple200, lightContrast: Palette.purple800)
        static let danger = Color(
            light: Palette.red650, dark: Palette.red200, lightContrast: Palette.red800)

        /// Stopped and removed bars, and frozen last known ones.
        static let frozen = Palette.grayFrozen

        /// The Kill? button, the same in light and dark.
        static let dangerFill = Palette.red600
        static let dangerFillHover = Palette.red700

        /// Text on the solid Benchmark chip.
        static let onBenchmark = Color(light: Palette.white, dark: Palette.ink900)

        /// Behind the Kill icon while hovered.
        static let killHover = Palette.red600.opacity(0.14)
    }

    /// `semantic.banner.*`: the service-down banner.
    enum Banner {
        static let dangerBg = Color(
            light: Palette.red600.opacity(0.08), dark: Palette.red200.opacity(0.10))
        static let dangerBorder = Color(
            light: Palette.red600.opacity(0.30), dark: Palette.red200.opacity(0.30))
        static let dangerFg = Color(light: Palette.red900, dark: Palette.red100)
    }

    /// `semantic.step.*`: the benchmark stepper.
    enum Step {
        static let upcoming = Color(
            light: .black.opacity(0.10), dark: .white.opacity(0.12),
            lightContrast: .black.opacity(0.3), darkContrast: .white.opacity(0.3))
    }

    /// `semantic.opacity.*`
    enum Opacity {
        /// The GPU's share of RAM inside the RAM bar's used fill.
        static let gpuShare = 0.45
        static let idleMark = 0.4
    }

    /// `space.*`, the 4 pt grid.
    enum Space {
        static let s2: CGFloat = 2
        static let s4: CGFloat = 4
        static let s6: CGFloat = 6
        static let s8: CGFloat = 8
        static let s10: CGFloat = 10
        static let s12: CGFloat = 12
        static let s14: CGFloat = 14
        static let s16: CGFloat = 16
        static let s20: CGFloat = 20
        static let s24: CGFloat = 24
    }

    /// `size.*`
    enum Size {
        enum Panel {
            static let width: CGFloat = 360
            static let maxHeight: CGFloat = 640
            static let padding: CGFloat = 10

            /// Between cards, and above each list row.
            static let gap: CGFloat = 6
        }

        enum Button {
            static let header: CGFloat = 28
            static let row: CGFloat = 28
        }

        enum Target {
            static let min: CGFloat = 24
        }

        static let tile: CGFloat = 20

        enum Chip {
            static let height: CGFloat = 18
        }

        enum Bar {
            static let edge: CGFloat = 4
            static let meter: CGFloat = 6
            static let tickWidth: CGFloat = 2
            static let tickHeight: CGFloat = 14
        }

        enum Settings {
            static let minWidth: CGFloat = 700
            static let minHeight: CGFloat = 470
            static let sidebar: CGFloat = 180
        }

        enum Focus {
            static let ring: CGFloat = 3
        }

        enum Menubar {
            static let mark: CGFloat = 16
        }

        /// `size.border.hc` from `tokens.hc.json`: borders under Increase Contrast.
        enum Border {
            static let hc: CGFloat = 1.5
        }
    }

    /// `radius.*`. Concentric: the panel's 22 minus its padding 10 gives the card's 12. The
    /// fallbacks are for macOS 14 and 15, which have no Liquid Glass.
    enum Radius {
        static let panel: CGFloat = 22
        static let card: CGFloat = 12
        static let banner: CGFloat = 12
        static let group: CGFloat = 10
        static let button: CGFloat = 14
        static let chip: CGFloat = 9
        static let tile: CGFloat = 5
        static let bar: CGFloat = 3
        static let edgeBar: CGFloat = 2
        static let fallbackPanel: CGFloat = 18
        static let fallbackCard: CGFloat = 8
    }

    /// `duration.*`, in seconds. `duration.panel-open` is left out: M0.2 replaced the 167 ms
    /// open animation with an instant open (Mehran, 2026-12-22).
    enum Duration {
        static let fade = 0.15
        static let reveal = 0.2
        static let cardLeave = 0.24
        static let meter = 0.6
        static let step = 0.7
        static let bar = 0.9
        static let killConfirm = 4.0
        static let endedHold = 4.0
        static let doublePressGuard = 0.3
    }

    /// `easing.*`
    enum Easing {
        static let reveal = CubicBezier(0.1, 0.9, 0.2, 1)
        static let standard = CubicBezier(0.4, 0, 0.2, 1)
        static let linear = CubicBezier(0, 0, 1, 1)
    }

    /// The durations and easings put together, as the views run them.
    enum Motion {
        /// Pin's width reveal.
        static let reveal = Easing.reveal.animation(duration: Duration.reveal)

        /// Cards entering and leaving, and the Resources card opening.
        static let cardLeave = Easing.standard.animation(duration: Duration.cardLeave)

        /// Bars follow the ticking time.
        static let bar = GlidingFillMotion.linear(Duration.bar)
        static let step = GlidingFillMotion.linear(Duration.step)
    }

    /// `type.*`: the panel and Settings roles, each multiplied by More options › Text Size
    /// (`type.scale`). macOS does not scale text with a system setting, so every text takes one
    /// of these. Reading one in a view's body subscribes the view to ``TextScale``, so a change
    /// redraws it. Native controls draw their own text (the segmented picker, the unit menus,
    /// the slider): those keep the system size.
    @MainActor
    enum Font {
        /// `type.panel.*`
        @MainActor
        enum Panel {
            static var summary: SwiftUI.Font { .system(size: sized(13), weight: .semibold) }
            static var heading: SwiftUI.Font { .system(size: sized(11), weight: .semibold) }
            static var command: SwiftUI.Font { .system(size: sized(12), design: .monospaced) }
            static var detail: SwiftUI.Font { .system(size: sized(11)) }
            static var id: SwiftUI.Font { .system(size: sized(11), design: .monospaced) }
            static var chip: SwiftUI.Font { .system(size: sized(11)) }
            static var action: SwiftUI.Font { .system(size: sized(12), weight: .semibold) }
            static var small: SwiftUI.Font { .system(size: sized(10)) }

            /// Not scaled, since the initials must fit their 20 pt tile.
            static let initials = SwiftUI.Font.system(
                size: 9, weight: .semibold, design: .monospaced)
        }

        /// `type.settings.*`
        @MainActor
        enum Settings {
            static var title: SwiftUI.Font { .system(size: sized(15), weight: .semibold) }
            static var headline: SwiftUI.Font { .system(size: sized(13), weight: .semibold) }
            static var body: SwiftUI.Font { .system(size: sized(13)) }
            static var callout: SwiftUI.Font { .system(size: sized(12)) }
            static var caption: SwiftUI.Font { .system(size: sized(10)) }
            static var key: SwiftUI.Font { .system(size: sized(10), design: .monospaced) }

            // Roles Settings needs that `tokens.json` lacks, kept at their sizes before the
            // merge (Mehran, 2026-12-22).
            static var bodyMono: SwiftUI.Font { .system(size: sized(13), design: .monospaced) }
            static var calloutMono: SwiftUI.Font {
                .system(size: sized(12), design: .monospaced)
            }
            static var captionStrong: SwiftUI.Font {
                .system(size: sized(10), weight: .semibold)
            }
        }

        /// The multiple that widths of text boxes follow, so a box keeps its digits visible.
        static var scale: CGFloat {
            CGFloat(TextScale.shared.size.scale)
        }

        private static func sized(_ points: CGFloat) -> CGFloat {
            points * scale
        }
    }

    // Not in the token files: the system accent's banner, and app values the design keeps.

    /// The banner while the service runs and the app carries a newer one: the user's accent.
    static let noticeFill = Color.accentColor.opacity(0.10)
    static let noticeBorder = Color.accentColor.opacity(0.30)

    /// Between header buttons: an on button's fill covers the whole button, so touching
    /// buttons would merge into one block.
    static let buttonGap = Space.s4

    static let chipText = Color(
        light: hex(0x3A3A3A), dark: hex(0xDEDEDE), lightContrast: .black, darkContrast: .white)

    /// Behind the Remove button while hovered.
    static let buttonHover = Color(light: .black.opacity(0.06), dark: .white.opacity(0.08))

    // Today's values that later milestones replace. Each goes away with its milestone, as
    // PROGRESS.md lists.

    /// M2.1 moves the panel to `Radius.panel` (22, or `Radius.fallbackPanel`).
    static let panelCornerRadius: CGFloat = 12

    /// M2.1 makes the header buttons glass circles.
    static let buttonRadius: CGFloat = 6

    /// M3.1 moves cards to `Radius.card` (12, or `Radius.fallbackCard`).
    static let cardRadius: CGFloat = 6

    /// Ended cards' tile, command and chip, until M3.1 strikes them through in muted text.
    static let endedOpacity = 0.5

    /// Last known jobs while the service is down, until M3.1.
    static let lastKnownOpacity = 0.55

    /// How far the list runs under the Resources card, for the notches beside its rounded top
    /// corners, until M3.1 decides on the notch clip.
    static let notchDepth: CGFloat = 6

    private static func hex(_ value: UInt32) -> Color {
        Color(
            red: Double((value >> 16) & 0xFF) / 255,
            green: Double((value >> 8) & 0xFF) / 255,
            blue: Double(value & 0xFF) / 255)
    }
}

/// A `cubicBezier` token's control points.
struct CubicBezier {
    let x1: Double
    let y1: Double
    let x2: Double
    let y2: Double

    init(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double) {
        self.x1 = x1
        self.y1 = y1
        self.x2 = x2
        self.y2 = y2
    }

    func animation(duration: Double) -> Animation {
        .timingCurve(x1, y1, x2, y2, duration: duration)
    }
}

/// The current More options › Text Size, which every text token and the row sizes read.
@MainActor
@Observable
final class TextScale {
    static let shared = TextScale()

    var size = TextSize.standard
}

extension Color {
    /// A color that follows the appearance it is drawn in, as the token files' light and dark
    /// values do. Increase Contrast picks the contrast pair; without one it changes nothing.
    init(light: Color, dark: Color, lightContrast: Color? = nil, darkContrast: Color? = nil) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            switch appearance.bestMatch(from: [
                .aqua, .darkAqua, .accessibilityHighContrastAqua,
                .accessibilityHighContrastDarkAqua,
            ]) {
            case .accessibilityHighContrastAqua: NSColor(lightContrast ?? light)
            case .accessibilityHighContrastDarkAqua: NSColor(darkContrast ?? dark)
            case .darkAqua: NSColor(dark)
            default: NSColor(light)
            }
        })
    }
}
