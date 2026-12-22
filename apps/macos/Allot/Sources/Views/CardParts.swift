import AllotContract
import AllotKit
import AppKit
import SwiftUI

/// The 20 pt tile before the command: the app's icon, the `terminal` symbol for a command-line
/// tool, or a queued job's `#N` in a dashed ring.
struct ProcessTile: View {
    private static let iconSize: CGFloat = 16
    private static let ringSize: CGFloat = 18

    let card: JobCard

    var body: some View {
        content
            .frame(width: Tokens.Size.tile, height: Tokens.Size.tile)
            .accessibilityHidden(true)
    }

    @ViewBuilder private var content: some View {
        if card.isQueued {
            Text(card.tile)
                .font(Tokens.Font.Panel.queueNumber)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .padding(.horizontal, 2)
                .frame(width: Self.ringSize, height: Self.ringSize)
                .overlay(
                    Circle().strokeBorder(
                        Tokens.Border.queueTile, style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
        } else if let icon = ProcessIcons.icon(forExe: card.exePath) {
            Image(nsImage: icon)
                .resizable()
                .interpolation(.high)
                .frame(width: Self.iconSize, height: Self.iconSize)
        } else {
            Image(systemName: "terminal")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(Tokens.Fg.muted)
                .frame(width: Tokens.Size.tile, height: Tokens.Size.tile)
                .background(
                    RoundedRectangle(cornerRadius: Tokens.Radius.tile).fill(Tokens.Surface.tile))
        }
    }
}

/// App icons by bundle path, for the app's life; failures are cached too.
@MainActor
enum ProcessIcons {
    private static var cache: [String: NSImage?] = [:]

    static func icon(forExe exe: String?) -> NSImage? {
        guard let bundle = ProcessIcon.bundlePath(forExe: exe) else {
            return nil
        }
        if let cached = cache[bundle] {
            return cached
        }
        let icon = FileManager.default.fileExists(atPath: bundle)
            ? NSWorkspace.shared.icon(forFile: bundle)
            : nil
        cache[bundle] = icon
        return icon
    }
}

extension View {
    /// The text buttons on a card (Remove, More, Keep and Pin): the system's small bordered
    /// capsule, with its text following Text Size.
    func cardTextButton() -> some View {
        font(Tokens.Font.Panel.detail)
            .lineLimit(1)
            .buttonStyle(MinimumTargetStyle(base: .bordered))
            .buttonBorderShape(.capsule)
            .controlSize(.small)
    }

    /// The one main button of a banner or the first-run card: the system's prominent capsule in
    /// the user's accent. It keeps its width, and the text beside it wraps.
    func primaryButton() -> some View {
        font(Tokens.Font.Panel.action)
            .lineLimit(1)
            .fixedSize()
            .buttonStyle(MinimumTargetStyle(base: .borderedProminent))
            .buttonBorderShape(.capsule)
            .controlSize(.regular)
    }
}

/// A system button style whose button also takes clicks just above and below it: macOS draws
/// these capsules lower than the smallest hit area. Neither look nor layout changes.
private struct MinimumTargetStyle<Base: PrimitiveButtonStyle>: PrimitiveButtonStyle {
    let base: Base

    // In front of the button, since the native one takes clicks in its margin and drops them;
    // the button itself is cut out, so it keeps its own press.
    func makeBody(configuration: Configuration) -> some View {
        Button(configuration)
            .buttonStyle(base)
            .overlay {
                Color.clear
                    .contentShape(TargetMargin(), eoFill: true)
                    .onTapGesture { configuration.trigger() }
                    .accessibilityHidden(true)
            }
    }
}

/// What a control lower than the smallest hit area lacks: the strips above and below it, when
/// filled by the even-odd rule.
private struct TargetMargin: Shape {
    func path(in rect: CGRect) -> Path {
        let missing = max(0, Tokens.Size.Target.min - rect.height)
        var path = Path(rect.insetBy(dx: 0, dy: -missing / 2))
        path.addRect(rect)
        return path
    }
}

/// The control at a card's right: Kill, the red Kill? confirm, Remove, or a spacer.
struct CardActionView: View {
    let id: Int64
    let card: JobCard

    /// What VoiceOver says for the control; its tooltip is the card's `actionName`.
    let label: String

    let actions: CardActions

    private static let actions: [CardAction] = [.kill, .confirm, .remove, .none]

    @State private var isHovered = false
    @State private var widths: [CardAction: CGFloat] = [:]
    // Plain buttons take focus only with Keyboard navigation on in System Settings. With it off
    // this stays empty, and Esc, the countdown and the panel closing still cancel a Kill?.
    @FocusState private var focused: CardAction?

    // Where the VoiceOver cursor is, apart from the keyboard's focus.
    @AccessibilityFocusState private var spoken: CardAction?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The Windows morph: Kill? grows in a little slower than the others.
    static func morph(to action: CardAction) -> Animation {
        action == .confirm ? Tokens.Motion.confirm : Tokens.Motion.cardAction
    }

    // Every action stays laid out and only the shown one is opaque, so the control's width
    // can move between theirs: Kill? grows out of Kill at its right edge and shrinks back into
    // it, and the chip beside it slides both ways. The card row animates that width; with
    // reduced motion the controls only crossfade.
    var body: some View {
        ZStack(alignment: .trailing) {
            ForEach(Self.actions, id: \.self) { action in
                let isShown = action == card.action
                button(for: action)
                    .fixedSize()
                    .onGeometryChange(for: CGFloat.self, of: \.size.width) { widths[action] = $0 }
                    .focused($focused, equals: action)
                    .accessibilityFocused($spoken, equals: action)
                    .opacity(isShown ? 1 : 0)
                    .disabled(!isShown)
                    .accessibilityHidden(!isShown)
            }
        }
        .animation(
            reduceMotion ? Tokens.Motion.crossfade : Self.morph(to: card.action),
            value: card.action)
        .frame(width: width, alignment: .trailing)
        .clippedAroundFocusRing()
        .buttonStyle(.plain)
        .help(card.actionName)
        .onHover { isHovered = $0 }
        .onKeyPress(.return) {
            press()
            return .handled
        }
        .onChange(of: card.action) { previous, action in
            followFocus(from: previous, to: action)
        }
        .onChange(of: focused) { previous, now in
            if previous == .confirm && now != .confirm && card.action == .confirm {
                actions.cancelConfirm(id)
            }
        }
    }

    // The buttons are separate views, so the focus has to follow the one that is shown. A Kill just
    // sent is no control any more, so the keyboard goes on to the next one.
    private func followFocus(from previous: CardAction, to action: CardAction) {
        if spoken == previous && action != .none {
            spoken = action
        }
        if action == .confirm {
            focused = .confirm
        } else if focused == previous {
            if action == .none {
                NSApp.keyWindow?.selectNextKeyView(nil)
            } else {
                focused = action
            }
        }
    }

    private func press() {
        switch card.action {
        case .kill, .confirm: actions.kill(id)
        case .remove: actions.remove(id)
        case .none: break
        }
    }

    // Once a Kill or Remove is sent, the button's place goes at once, so the chip slides right
    // in one move rather than to a spacer and again when allotd answers.
    private var width: CGFloat {
        if card.action == .none && (card.isSending || card.isEnded) {
            return 0
        }
        return widths[card.action] ?? Tokens.Size.Button.row
    }

    @ViewBuilder private func button(for action: CardAction) -> some View {
        Group {
            switch action {
            case .kill:
                Button {
                    actions.kill(id)
                } label: {
                    Image(systemName: "xmark.circle")
                        .font(.system(size: 15))
                        .foregroundStyle(Tokens.Fg.muted)
                        .frame(width: Tokens.Size.Button.row, height: Tokens.Size.Button.row)
                        .background(Circle().fill(isHovered ? Tokens.Status.killHover : .clear))
                        .contentShape(Rectangle())
                        .contentShape(.focusEffect, Circle())
                }
            case .confirm:
                Button {
                    actions.kill(id)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 14))
                        Text("Kill?")
                            .font(Tokens.Font.Panel.action)
                    }
                    .foregroundStyle(Tokens.Fg.onDanger)
                    .padding(EdgeInsets(top: 0, leading: 7, bottom: 0, trailing: 10))
                    .frame(height: Tokens.Size.Button.row)
                    .background(
                        Capsule().fill(
                            isHovered ? Tokens.Status.dangerFillHover : Tokens.Status.dangerFill))
                    .contentShape(Rectangle())
                    .contentShape(.focusEffect, Capsule().inset(by: -Tokens.Size.Focus.gap))
                }
                .accessibilityHint("Stops the command and its child processes")
            case .remove:
                Button("Remove") {
                    actions.remove(id)
                }
                .cardTextButton()
            case .none:
                Color.clear
                    .frame(width: Tokens.Size.Button.row, height: Tokens.Size.Button.row)
            }
        }
        .accessibilityLabel(label)
    }
}

/// The More, Keep and Pin buttons of a resized job, in the look of Remove, each named for the
/// job and explained by its tooltip.
struct AnswerStripView: View {
    let id: Int64
    let strip: AnswerStrip
    let actions: CardActions

    var body: some View {
        HStack(spacing: Tokens.Space.s6) {
            ForEach(strip.buttons, id: \.answer) { button in
                Button(button.label) {
                    actions.answer(id, button.answer)
                }
                .cardTextButton()
                .help(button.tooltip)
                .accessibilityLabel(button.name)
                .accessibilityHint(button.tooltip)
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .contain)
    }
}

/// The capsule bar under a card's detail line: elapsed or waited against the estimate.
struct EdgeBar: View {
    let fraction: Double
    let tone: EdgeBarTone

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack(alignment: .leading) {
            if tone == .waitingDashed {
                Dashes(colour: colour)
            } else {
                Tokens.track
                GlidingFill(
                    start: 0, end: fraction, colour: colour,
                    motion: reduceMotion ? nil : Tokens.Motion.bar, isCapsule: true)
            }
        }
        .frame(height: Tokens.Size.Bar.edge)
        .clipShape(Capsule())
        .accessibilityHidden(true)
    }

    private var colour: Color {
        switch tone {
        case .running: Tokens.Status.running
        case .over, .waiting, .waitingDashed: Tokens.Status.waiting
        case .frozen, .none: Tokens.Status.frozen
        }
    }
}

/// A wait with no estimate: 6 pt of amber, then a 6 pt gap, along the bar.
private struct Dashes: View {
    let colour: Color

    var body: some View {
        DrawingView { context, size, environment in
            context.setFillColor(colour.cgColor(in: environment))
            var x: CGFloat = 0
            while x < size.width {
                context.fill(CGRect(x: x, y: 0, width: 6, height: size.height))
                x += 12
            }
        }
    }
}

/// A benchmark's Drain / Quiet / Run stepper: three segments of 1 / 1.4 / 1 with 6 pt
/// between them, each a 3 pt bar above its label; the current Quiet has a tick per second of
/// quiet.
struct BenchmarkStepper: View {
    private static let barHeight: CGFloat = 3
    private static let labelGap: CGFloat = 3

    let steps: BenchmarkSteps

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geometry in
            let unit = (geometry.size.width - 12) / 3.4
            HStack(alignment: .top, spacing: 6) {
                segment(.drain, "Drain", width: unit) {
                    bar(fill(for: .drain), width: unit)
                }
                segment(.quiet, "Quiet", width: unit * 1.4) {
                    if steps.current == .quiet {
                        ticks(width: unit * 1.4)
                    } else {
                        bar(fill(for: .quiet), width: unit * 1.4)
                    }
                }
                segment(.run, "Run", width: unit) {
                    ZStack(alignment: .leading) {
                        bar(fill(for: .run), width: unit)
                        if steps.current == .run {
                            GlidingFill(
                                start: 0, end: steps.runFraction, colour: Tokens.Status.benchmark,
                                motion: reduceMotion ? nil : Tokens.Motion.step, isCapsule: true
                            )
                            .frame(width: max(0, unit), height: Self.barHeight)
                            .clipShape(Capsule())
                        }
                    }
                }
            }
        }
        // A GeometryReader takes no height from its content, so the label's is set here.
        .frame(height: Self.barHeight + Self.labelGap + 14 * Tokens.Font.scale)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
    }

    private func segment<Bar: View>(
        _ step: BenchmarkStep,
        _ label: String,
        width: CGFloat,
        @ViewBuilder bar: () -> Bar
    ) -> some View {
        VStack(alignment: .leading, spacing: Self.labelGap) {
            bar()
            Text(label)
                .font(Tokens.Font.Panel.small)
                .foregroundStyle(step == steps.current ? Tokens.Fg.default : Tokens.Fg.muted)
        }
        .frame(width: width, alignment: .leading)
    }

    private func bar(_ colour: Color, width: CGFloat) -> some View {
        Capsule()
            .fill(colour)
            .frame(width: max(0, width), height: Self.barHeight)
    }

    private func ticks(width: CGFloat) -> some View {
        let count = BenchmarkSteps.tickCount
        let tick = (width - CGFloat(count - 1) * 2) / CGFloat(count)
        return HStack(spacing: 2) {
            ForEach(0..<count, id: \.self) { index in
                bar(
                    index < steps.quietTicks ? Tokens.Status.benchmark : Tokens.Step.upcoming,
                    width: tick)
            }
        }
    }

    // Active: solid purple; completed: purple at 35%; upcoming: the track.
    private func fill(for step: BenchmarkStep) -> Color {
        if steps.current == .done || step < steps.current {
            return Tokens.Status.benchmark.opacity(0.35)
        }
        return step == steps.current && step != .run
            ? Tokens.Status.benchmark : Tokens.Step.upcoming
    }

    private var accessibilityText: String {
        switch steps.current {
        case .drain: "Step 1 of 3, Drain"
        case .quiet: "Step 2 of 3, Quiet, \(steps.quietTicks) of \(BenchmarkSteps.tickCount) s"
        case .run: "Step 3 of 3, Run"
        case .done: "All steps done"
        }
    }
}
