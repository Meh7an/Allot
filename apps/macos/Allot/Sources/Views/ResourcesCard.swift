import AllotKit
import SwiftUI

/// The docked Resources card: a header that toggles between the summary and the meter rows,
/// then the drives and the legend.
struct ResourcesCard: View {
    let view: ResourcesView
    let toggle: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    // The rows fold shut by their height while the summary fades in over the same 240 ms; a
    // toggle mid-way turns around from where it is. The rows stay laid out when collapsed
    // (folded to nothing) rather than being removed, since SwiftUI draws a removed view outside
    // the card's clip while it leaves. With reduced motion both change at once.
    var body: some View {
        VStack(spacing: 0) {
            Button(action: toggle) {
                HStack(spacing: Tokens.Space.s8) {
                    Text("Resources")
                        .font(Tokens.Font.Panel.heading)
                        .fixedSize()
                    ZStack(alignment: .trailing) {
                        // At Larger the summary is wider than its place; shrunk it still shows
                        // every meter, where an ellipsis would hide the GPU.
                        Text(view.summary)
                            .font(Tokens.Font.Panel.detail)
                            .monospacedDigit()
                            .lineLimit(1)
                            .minimumScaleFactor(0.7)
                            .opacity(view.isExpanded ? 0 : 1)
                        CpuTrace(samples: view.meters.first { $0.id == "cpu" }?.spark ?? [])
                            .opacity(view.isExpanded ? 1 : 0)
                    }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 10, weight: .semibold))
                        .rotationEffect(.degrees(view.isExpanded ? 0 : -90))
                }
                .foregroundStyle(Tokens.Fg.muted)
                .padding(.horizontal, Tokens.Space.s12)
                .frame(minHeight: 36)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(view.isExpanded ? "Collapse resources" : "Expand resources")
            .accessibilityLabel("Resources")
            .accessibilityValue(view.isExpanded ? "Expanded" : "Collapsed, \(view.summary)")
            // The card clips to its edge, which the button fills, so the ring goes inside.
            .contentShape(
                .focusEffect,
                RoundedRectangle(cornerRadius: PanelLook.cardRadius)
                    .inset(by: Tokens.Size.Focus.ring))

            ResourceRows(view: view)
                .folded(view.isExpanded ? 1 : 0)
                .allowsHitTesting(view.isExpanded)
                .accessibilityHidden(!view.isExpanded)
        }
        .clipped()
        .cardFrame()
        .animation(reduceMotion ? nil : Tokens.Motion.cardLeave, value: view.isExpanded)
    }
}

/// The CPU sparkline and the time it covers: allotd keeps 24 samples, one a second.
private struct CpuTrace: View {
    let samples: [Double]

    var body: some View {
        if !samples.isEmpty {
            HStack(spacing: Tokens.Space.s6) {
                Text("CPU, 24 s")
                    .font(Tokens.Font.Panel.small)
                    .monospacedDigit()
                    .lineLimit(1)
                Sparkline(samples: samples)
                    .frame(width: 44, height: 16)
            }
        }
    }
}

private struct ResourceRows: View {
    let view: ResourcesView

    var body: some View {
        VStack(spacing: 0) {
            if view.allOff {
                Text("All meters are off. Turn them on in Settings › Panel.")
                    .font(Tokens.Font.Panel.detail)
                    .foregroundStyle(Tokens.Fg.muted)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, Tokens.Space.s12)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ForEach(view.meters) { row in
                MeterRowView(row: row)
            }
            if view.showsSeparator {
                Rectangle()
                    .fill(Tokens.Border.separator)
                    .frame(height: 0.5)
                    .padding(.vertical, Tokens.Space.s4)
                    .padding(.horizontal, Tokens.Space.s12)
            }
            ForEach(view.drives) { drive in
                DriveRowView(drive: drive)
            }
            if view.showsLegend || view.showsSharedLegend {
                Legend(reserved: view.showsLegend, shared: view.showsSharedLegend)
                    .padding(.top, Tokens.Space.s4)
                    .padding(.horizontal, Tokens.Space.s12)
            }
        }
        .padding(.bottom, Tokens.Space.s10)
    }
}

/// The row grid: a 48 pt label, the bar, and a 108 pt value, growing with the text alike in
/// every row.
private struct RowGrid<Middle: View, Value: View>: View {
    static var spacing: CGFloat { Tokens.Space.s8 }

    let label: String
    let middle: Middle
    let value: Value

    init(label: String, @ViewBuilder middle: () -> Middle, @ViewBuilder value: () -> Value) {
        self.label = label
        self.middle = middle()
        self.value = value()
    }

    // Without the zero minimum the middle asks for its content's width, and one row that wants
    // more than its place pushes the whole card past the panel's edge.
    var body: some View {
        let columns = MeterColumns(scale: TextScale.shared.size.scale)
        HStack(spacing: Self.spacing) {
            Text(label)
                .foregroundStyle(Tokens.Fg.default)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(width: columns.label, alignment: .leading)
            middle
                .frame(minWidth: 0, maxWidth: .infinity)
            value
                .monospacedDigit()
                .foregroundStyle(Tokens.Fg.muted)
                .lineLimit(1)
                .frame(width: columns.value, alignment: .trailing)
        }
        .font(Tokens.Font.Panel.detail)
        .padding(.horizontal, Tokens.Space.s12)
        .frame(minHeight: Tokens.Size.Target.min)
    }
}

private struct MeterRowView: View {
    let row: MeterRow

    var body: some View {
        RowGrid(label: row.label) {
            BulletBar(row: row)
        } value: {
            Text(row.value)
        }
        // The whole row carries the bar's tooltip: the 6 pt bar is hard to hit.
        .contentShape(Rectangle())
        .help(row.tooltip)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.label)
        .accessibilityValue(row.spokenUse)
        .accessibilityHint(row.spokenValue)
        .accessibilityCustomContent("Details", row.spokenValue)
    }
}

/// A drive's bar and space, with its activity beside the bar. Larger text leaves the bar no room
/// there, so the activity takes a line of its own. That follows Text Size and not the activity's
/// width, which changes with every poll and would move the card.
private struct DriveRowView: View {
    let drive: DriveRow

    var body: some View {
        let size = TextScale.shared.size
        let isStacked = size != .standard
        VStack(alignment: .leading, spacing: 0) {
            RowGrid(label: drive.label) {
                HStack(spacing: Tokens.Space.s8) {
                    DriveBar(used: drive.used)
                    if !isStacked && !drive.activity.isEmpty {
                        activity
                            .layoutPriority(1)
                    }
                }
            } value: {
                Text(drive.value)
            }
            if isStacked && !drive.activity.isEmpty {
                activity
                    .padding(
                        .leading,
                        Tokens.Space.s12 + MeterColumns(scale: size.scale).label
                            + RowGrid<DriveBar, Text>.spacing)
                    .padding(.trailing, Tokens.Space.s12)
                    // Closer to its own bar than to the next drive.
                    .padding(.top, -Tokens.Space.s4)
                    .padding(.bottom, Tokens.Space.s6)
            }
        }
        .contentShape(Rectangle())
        .help(drive.id)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(drive.label)
        .accessibilityValue(drive.spokenUse)
        .accessibilityHint(drive.spokenValue)
        .accessibilityCustomContent("Details", drive.spokenValue)
    }

    private var activity: some View {
        Text(drive.activity)
            .font(Tokens.Font.Panel.small)
            .monospacedDigit()
            .foregroundStyle(Tokens.Fg.muted)
            .lineLimit(1)
    }
}

private struct DriveBar: View {
    let used: Double

    var body: some View {
        GeometryReader { proxy in
            Tokens.Meter.drive
                .frame(width: proxy.size.width * CGFloat(used))
        }
        .background(Tokens.track)
        .frame(height: Tokens.Size.Bar.meter)
        .clipShape(Capsule())
        .frame(minWidth: 24)
    }
}

/// The 6 pt bullet bar: the track, hatched headroom from `headroom` on, the used fill (its GPU
/// share lighter, at its end), and the 2 by 14 pt reserved tick reaching above and below. The
/// fill glides over 600 ms to each new value; the first value shows at once.
private struct BulletBar: View {
    private static let glide = GlidingFillMotion.easeOut(Tokens.Duration.meter)

    let row: MeterRow

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let shared = row.shared ?? 0
        let motion = reduceMotion ? nil : Self.glide
        ZStack {
            BarTrack(headroom: row.headroom)
                .equatable()
            GlidingFill(
                start: 0, end: row.used - shared, colour: Tokens.Meter.fill, motion: motion)
            GlidingFill(
                start: row.used - shared, end: row.used,
                colour: Tokens.Meter.fill.opacity(Tokens.Opacity.gpuShare), motion: motion)
        }
        .frame(height: Tokens.Size.Bar.meter)
        .clipShape(Capsule())
        .overlay {
            ReservedTick(reserved: row.reserved)
                .equatable()
                .frame(height: ReservedTick.height)
        }
        .frame(height: ReservedTick.height)
    }
}

/// A bar's track and hatched headroom, redrawn only when the headroom moves.
private struct BarTrack: View, Equatable {
    let headroom: Double

    var body: some View {
        DrawingView { context, size, environment in
            let bar = CGRect(origin: .zero, size: size)
            context.setFillColor(Tokens.track.cgColor(in: environment))
            context.fill(bar)
            drawHatch(in: context, bar: bar, environment: environment)
        }
    }

    // 1.5 pt diagonal lines every 4·√2 pt, as the handoff's 135° repeating gradient.
    private func drawHatch(in context: CGContext, bar: CGRect, environment: EnvironmentValues) {
        let start = bar.width * CGFloat(headroom)
        guard start < bar.width else {
            return
        }
        let hatch = CGRect(x: start, y: bar.minY, width: bar.width - start, height: bar.height)
        context.saveGState()
        context.clip(to: hatch)
        context.setFillColor(Tokens.Hatch.back.cgColor(in: environment))
        context.fill(hatch)
        let step = 4 * 2.0.squareRoot()
        var x = hatch.minX - bar.height
        while x < hatch.maxX {
            context.move(to: CGPoint(x: x, y: bar.maxY))
            context.addLine(to: CGPoint(x: x + bar.height, y: bar.minY))
            x += step
        }
        context.setStrokeColor(Tokens.Hatch.line.cgColor(in: environment))
        context.setLineWidth(1.5)
        context.strokePath()
        context.restoreGState()
    }
}

/// The reserved tick across a bar, with a ring in the surface color that sets it off from the
/// fill. Redrawn only when it moves.
private struct ReservedTick: View, Equatable {
    static let height = size.height + 2 * ring

    private static let size = CGSize(
        width: Tokens.Size.Bar.tickWidth, height: Tokens.Size.Bar.tickHeight)
    private static let ring: CGFloat = 1.5
    private static let radius: CGFloat = 1

    let reserved: Double?

    var body: some View {
        DrawingView { context, canvas, environment in
            guard let reserved else {
                return
            }
            let size = Self.size
            let mid = canvas.width * CGFloat(reserved)
            let x = min(max(mid - size.width / 2, 0), canvas.width - size.width)
            let y = (canvas.height - size.height) / 2
            let tick = CGRect(x: x, y: y, width: size.width, height: size.height)
            fill(
                tick.insetBy(dx: -Self.ring, dy: -Self.ring), radius: Self.radius + Self.ring,
                with: Tokens.Meter.tickRing.cgColor(in: environment), in: context)
            fill(
                tick, radius: Self.radius, with: Tokens.Meter.fill.cgColor(in: environment),
                in: context)
        }
    }

    private func fill(
        _ rect: CGRect,
        radius: CGFloat,
        with colour: CGColor,
        in context: CGContext
    ) {
        context.addPath(
            CGPath(
                roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
        context.setFillColor(colour)
        context.fillPath()
    }
}

/// The CPU's last 24 samples, aligned right.
private struct Sparkline: View {
    private static let slots = 24

    let samples: [Double]

    var body: some View {
        DrawingView { context, size, environment in
            guard samples.count > 1 else {
                return
            }
            let step = size.width / CGFloat(Self.slots - 1)
            let offset = Self.slots - samples.count
            for (index, sample) in samples.enumerated() {
                let point = CGPoint(
                    x: CGFloat(offset + index) * step,
                    y: size.height - 1 - CGFloat(sample) * (size.height - 2))
                if index == 0 {
                    context.move(to: point)
                } else {
                    context.addLine(to: point)
                }
            }
            context.setStrokeColor(Tokens.Meter.fill.cgColor(in: environment))
            context.setLineWidth(1.3)
            context.setLineCap(.round)
            context.setLineJoin(.round)
            context.strokePath()
        }
    }
}

private struct Legend: View {
    private static let swatch = CGSize(width: 10, height: Tokens.Size.Bar.meter)

    let reserved: Bool
    let shared: Bool

    var body: some View {
        HStack(spacing: Tokens.Space.s8) {
            item("Used") {
                swatch(Tokens.Meter.fill)
            }
            if shared {
                item("GPU share") {
                    swatch(Tokens.Meter.fill.opacity(Tokens.Opacity.gpuShare))
                }
            }
            if reserved {
                item("Reserved") {
                    Capsule()
                        .fill(Tokens.Meter.fill)
                        .frame(width: Tokens.Size.Bar.tickWidth, height: 10)
                }
            }
            item("Kept free") {
                swatch(BarTrack(headroom: 0).equatable())
            }
            Spacer(minLength: 0)
        }
        .font(Tokens.Font.Panel.small)
        .lineLimit(1)
        .foregroundStyle(Tokens.Fg.muted)
        .accessibilityElement(children: .combine)
    }

    private func swatch(_ content: some View) -> some View {
        content
            .frame(width: Self.swatch.width, height: Self.swatch.height)
            .clipShape(RoundedRectangle(cornerRadius: Tokens.Radius.edgeBar))
    }

    private func item(_ title: String, @ViewBuilder swatch: () -> some View) -> some View {
        HStack(spacing: 3) {
            swatch()
            Text(title)
        }
    }
}
