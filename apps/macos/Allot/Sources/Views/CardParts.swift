import AllotContract
import AllotKit
import AppKit
import SwiftUI

/// The 20 pt tile before the command: the app's icon, the initials, or a queued job's dashed
/// `#N`.
struct ProcessTile: View {
    let card: JobCard

    var body: some View {
        Group {
            if card.isQueued {
                Text(card.tile)
                    .font(Tokens.Font.Panel.initials)
                    .foregroundStyle(.secondary)
                    .frame(width: 20, height: 20)
                    .overlay(
                        RoundedRectangle(cornerRadius: 4)
                            .strokeBorder(
                                Tokens.Border.queueTile,
                                style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
            } else if let icon = ProcessIcons.icon(forExe: card.exePath) {
                Image(nsImage: icon)
                    .resizable()
                    .interpolation(.high)
                    .frame(width: 16, height: 16)
                    .frame(width: 20, height: 20)
            } else {
                Text(card.tile)
                    .font(Tokens.Font.Panel.initials)
                    .frame(width: 20, height: 20)
                    .background(RoundedRectangle(cornerRadius: 4).fill(Tokens.Surface.tile))
            }
        }
        .accessibilityHidden(true)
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

/// The 32 pt control at a card's right: Kill, the red Kill? confirm, Remove, or a spacer.
struct CardActionView: View {
    let id: Int64
    let card: JobCard
    let actions: CardActions

    private static let actions: [CardAction] = [.kill, .confirm, .remove, .none]

    @State private var isHovered = false
    @State private var widths: [CardAction: CGFloat] = [:]
    // Plain buttons take focus only with Keyboard navigation on in System Settings. With it off
    // this stays empty, and Esc, the countdown and the panel closing still cancel a Kill?.
    @FocusState private var focused: CardAction?

    /// The Windows morph: Kill? fades in over 167 ms, the others over 120 ms.
    static func morph(to action: CardAction) -> Animation {
        .easeOut(duration: action == .confirm ? 0.167 : 0.12)
    }

    // Every action stays laid out and only the shown one is opaque, so the control's width
    // can move between theirs: Kill? grows out of Kill at its right edge and shrinks back into
    // it, and the chip beside it slides both ways. The card row animates that width (not with
    // reduced motion); the fade always runs.
    var body: some View {
        ZStack(alignment: .trailing) {
            ForEach(Self.actions, id: \.self) { action in
                let isShown = action == card.action
                button(for: action)
                    .fixedSize()
                    .onGeometryChange(for: CGFloat.self, of: \.size.width) { widths[action] = $0 }
                    .focused($focused, equals: action)
                    .opacity(isShown ? 1 : 0)
                    .disabled(!isShown)
                    .accessibilityHidden(!isShown)
            }
        }
        .animation(Self.morph(to: card.action), value: card.action)
        .frame(width: width, alignment: .trailing)
        .clipped()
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
        return widths[card.action] ?? 32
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
                        .foregroundStyle(.secondary)
                        .frame(width: 32, height: 32)
                        .background(
                            RoundedRectangle(cornerRadius: 4)
                                .fill(isHovered ? Tokens.Status.killHover : .clear))
                        .contentShape(Rectangle())
                }
            case .confirm:
                Button {
                    actions.kill(id)
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 14))
                        Text("Kill?")
                            .font(Tokens.Font.Panel.action)
                    }
                    .foregroundStyle(.white)
                    .padding(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 10))
                    .frame(height: 32)
                    .background(
                        RoundedRectangle(cornerRadius: 4)
                            .fill(
                                isHovered
                                    ? Tokens.Status.dangerFillHover : Tokens.Status.dangerFill))
                    .contentShape(Rectangle())
                }
                .accessibilityHint("Stops the command and its child processes")
            case .remove:
                Button {
                    actions.remove(id)
                } label: {
                    Text("Remove")
                        .font(Tokens.Font.Panel.detail)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 8)
                        .frame(height: 32)
                        .background(
                            RoundedRectangle(cornerRadius: 4)
                                .fill(isHovered ? Tokens.buttonHover : .clear))
                        .contentShape(Rectangle())
                }
            case .none:
                Color.clear
                    .frame(width: 32, height: 32)
            }
        }
        .accessibilityLabel(card.actionName)
    }
}

/// The More, Keep and Pin buttons under a resize line: small text buttons in the style of
/// Remove, each named for the job and explained by its tooltip.
struct AnswerStripView: View {
    let id: Int64
    let strip: AnswerStrip
    let actions: CardActions

    var body: some View {
        HStack(spacing: 2) {
            ForEach(strip.buttons, id: \.answer) { button in
                AnswerButtonView(button: button) {
                    actions.answer(id, button.answer)
                }
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .contain)
    }
}

private struct AnswerButtonView: View {
    let button: AnswerButton
    let send: () -> Void

    @State private var isHovered = false

    var body: some View {
        Button(action: send) {
            Text(button.label)
                .font(Tokens.Font.Panel.detail)
                .foregroundStyle(.secondary)
                .padding(.horizontal, 8)
                .frame(height: 24)
                .background(
                    RoundedRectangle(cornerRadius: 4)
                        .fill(isHovered ? Tokens.buttonHover : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .help(button.tooltip)
        .accessibilityLabel(button.name)
        .accessibilityHint(button.tooltip)
    }
}

/// The 2 pt bar along a card's bottom: elapsed or waited against the estimate.
struct EdgeBar: View {
    let fraction: Double
    let tone: EdgeBarTone

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack(alignment: .leading) {
            Tokens.track
            switch tone {
            case .waitingDashed:
                Dashes(colour: Tokens.Status.waiting)
            case .none:
                EmptyView()
            default:
                GlidingFill(
                    start: 0, end: fraction, colour: colour,
                    motion: reduceMotion ? nil : Tokens.Motion.bar)
            }
        }
        .frame(height: 2)
        .opacity(tone == .none ? 0 : 1)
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

/// A wait with no estimate: 6 pt of amber, then 6 pt of amber at 18%, across the card.
private struct Dashes: View {
    let colour: Color

    var body: some View {
        DrawingView { context, size, environment in
            context.setFillColor(colour.opacity(0.18).cgColor(in: environment))
            context.fill(CGRect(origin: .zero, size: size))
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
/// between them, each a 3 pt bar above its label; Quiet has a tick per second of quiet.
struct BenchmarkStepper: View {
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
                    ticks(width: unit * 1.4)
                }
                segment(.run, "Run", width: unit) {
                    ZStack(alignment: .leading) {
                        bar(fill(for: .run), width: unit)
                        if steps.current == .run {
                            GlidingFill(
                                start: 0, end: steps.runFraction, colour: Tokens.Status.benchmark,
                                motion: reduceMotion ? nil : Tokens.Motion.step
                            )
                            .frame(width: max(0, unit), height: 3)
                            .clipShape(RoundedRectangle(cornerRadius: 1))
                        }
                    }
                }
            }
        }
        // A GeometryReader takes no height from its content, so the label's is set here.
        .frame(height: 3 + 2 + 14 * CGFloat(TextScale.shared.size.scale))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
    }

    private func segment<Bar: View>(
        _ step: BenchmarkStep,
        _ label: String,
        width: CGFloat,
        @ViewBuilder bar: () -> Bar
    ) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            bar()
            Text(label)
                .font(Tokens.Font.Panel.small)
                .foregroundStyle(labelColour(step))
        }
        .frame(width: width, alignment: .leading)
    }

    private func bar(_ colour: Color, width: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: 1)
            .fill(colour)
            .frame(width: max(0, width), height: 3)
    }

    private func ticks(width: CGFloat) -> some View {
        let count = BenchmarkSteps.tickCount
        let tick = (width - CGFloat(count - 1) * 2) / CGFloat(count)
        return HStack(spacing: 2) {
            ForEach(0..<count, id: \.self) { index in
                bar(tickColour(index), width: tick)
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

    private func tickColour(_ index: Int) -> Color {
        switch steps.current {
        case .drain: Tokens.Step.upcoming
        case .quiet: index < steps.quietTicks ? Tokens.Status.benchmark : Tokens.Step.upcoming
        case .run, .done: Tokens.Status.benchmark.opacity(0.35)
        }
    }

    private func labelColour(_ step: BenchmarkStep) -> Color {
        if step == steps.current {
            return .primary
        }
        return step < steps.current ? .secondary : Tokens.Fg.muted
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
