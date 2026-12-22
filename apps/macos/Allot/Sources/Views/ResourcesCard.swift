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
                HStack(spacing: 8) {
                    Text("Resources")
                        .font(Tokens.Font.Panel.heading)
                    Text(view.summary)
                        .font(Tokens.Font.Panel.detail)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .opacity(view.isExpanded ? 0 : 1)
                    // Up while collapsed, down while expanded, as on Windows.
                    Image(systemName: "chevron.up")
                        .font(.system(size: 11, weight: .semibold))
                        .rotationEffect(.degrees(view.isExpanded ? 180 : 0))
                        .frame(width: 32, height: 32)
                }
                .padding(.leading, 12)
                .padding(.trailing, 4)
                .frame(minHeight: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(view.isExpanded ? "Collapse resources" : "Expand resources")
            .accessibilityLabel("Resources")
            .accessibilityValue(view.isExpanded ? "Expanded" : "Collapsed")
            .accessibilityHint(view.summary)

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

private struct ResourceRows: View {
    let view: ResourcesView

    var body: some View {
        VStack(spacing: 0) {
            if view.allOff {
                Text("All meters are off. Turn them on from More options › Meters.")
                    .font(Tokens.Font.Panel.detail)
                    .foregroundStyle(.secondary)
                    .padding(EdgeInsets(top: 2, leading: 12, bottom: 10, trailing: 12))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ForEach(view.meters) { row in
                MeterRowView(row: row)
            }
            if view.showsSeparator {
                Rectangle()
                    .fill(Tokens.Border.separator)
                    .frame(height: 1)
                    .padding(EdgeInsets(top: 4, leading: 12, bottom: 4, trailing: 12))
            }
            ForEach(view.drives) { drive in
                DriveRowView(drive: drive)
            }
            if view.showsLegend || view.showsSharedLegend {
                Legend(reserved: view.showsLegend, shared: view.showsSharedLegend)
                    .padding(EdgeInsets(top: 4, leading: 12, bottom: 8, trailing: 12))
            } else {
                Spacer().frame(height: 6)
            }
        }
    }
}

/// The row grid of the handoff: a 48 pt label, the bar, and a 108 pt value, growing with the text
/// alike in every row.
private struct RowGrid<Middle: View, Value: View>: View {
    let label: String
    let middle: Middle
    let value: Value

    init(label: String, @ViewBuilder middle: () -> Middle, @ViewBuilder value: () -> Value) {
        self.label = label
        self.middle = middle()
        self.value = value()
    }

    var body: some View {
        let columns = MeterColumns(scale: TextScale.shared.size.scale)
        HStack(spacing: 8) {
            Text(label)
                .font(Tokens.Font.Panel.heading)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(width: columns.label, alignment: .leading)
            middle
                .frame(maxWidth: .infinity)
            value
                .frame(width: columns.value, alignment: .trailing)
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 28)
    }
}

private struct MeterRowView: View {
    let row: MeterRow

    var body: some View {
        RowGrid(label: row.label) {
            BulletBar(row: row)
        } value: {
            HStack(spacing: 6) {
                if !row.spark.isEmpty {
                    Sparkline(samples: row.spark)
                        .frame(width: 36, height: 14)
                        .accessibilityHidden(true)
                }
                Text(row.value)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
                    .lineLimit(1)
            }
        }
        // The whole 28 pt row carries the bar's tooltip: the 6 pt bar is hard to hit.
        .contentShape(Rectangle())
        .help(row.tooltip)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.label)
        .accessibilityValue(row.spokenValue)
    }
}

private struct DriveRowView: View {
    let drive: DriveRow

    var body: some View {
        RowGrid(label: drive.label) {
            HStack(spacing: 8) {
                GeometryReader { proxy in
                    ZStack(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 2).fill(Tokens.track)
                        RoundedRectangle(cornerRadius: 2)
                            .fill(Tokens.Meter.drive)
                            .frame(width: proxy.size.width * CGFloat(drive.used))
                    }
                }
                .frame(height: 4)
                if !drive.activity.isEmpty {
                    Text(drive.activity)
                        .font(Tokens.Font.Panel.small)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
        } value: {
            Text(drive.value)
                .font(Tokens.Font.Panel.detail)
                .monospacedDigit()
                .lineLimit(1)
        }
        .help(drive.id)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(drive.label)
        .accessibilityValue(drive.spokenValue)
    }
}

/// The 6 pt bullet bar: the track, hatched headroom from `headroom` on, the used fill (its GPU
/// share lighter, at its end), and the 2 by 14 pt reserved tick reaching above and below. The
/// fill glides over 600 ms to each new value; the first value shows at once.
private struct BulletBar: View {
    private static let barHeight: CGFloat = 6
    private static let tickSize = CGSize(width: 2, height: 14)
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
                start: 0, end: row.used - shared, colour: .accentColor, motion: motion)
            GlidingFill(
                start: row.used - shared, end: row.used,
                colour: .accentColor.opacity(Tokens.Opacity.gpuShare), motion: motion)
        }
        .frame(height: Self.barHeight)
        .clipShape(RoundedRectangle(cornerRadius: 2))
        .overlay {
            ReservedTick(reserved: row.reserved, size: Self.tickSize)
                .equatable()
                .frame(height: Self.tickSize.height + 2)
        }
        .frame(height: Self.tickSize.height + 2)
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

/// The reserved tick across a bar, redrawn only when it moves.
private struct ReservedTick: View, Equatable {
    let reserved: Double?
    let size: CGSize

    var body: some View {
        DrawingView { context, canvas, environment in
            guard let reserved else {
                return
            }
            let mid = canvas.width * CGFloat(reserved)
            let x = min(max(mid - size.width / 2, 0), canvas.width - size.width)
            let y = (canvas.height - size.height) / 2
            let tick = CGRect(x: x, y: y, width: size.width, height: size.height)
            context.setFillColor(Tokens.Meter.tickRing.cgColor(in: environment))
            context.fill(tick.insetBy(dx: -1, dy: -1))
            context.setFillColor(Color.primary.cgColor(in: environment))
            context.fill(tick)
        }
    }
}

/// The CPU's last 24 samples, aligned right in a 44 by 16 view box as on the handoff.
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
            context.setStrokeColor(Color.accentColor.cgColor(in: environment))
            context.setLineWidth(1.4)
            context.setLineCap(.round)
            context.setLineJoin(.round)
            context.strokePath()
        }
    }
}

private struct Legend: View {
    let reserved: Bool
    let shared: Bool

    var body: some View {
        HStack(spacing: 12) {
            item("Used") {
                RoundedRectangle(cornerRadius: 2).fill(Color.accentColor)
                    .frame(width: 10, height: 6)
            }
            if shared {
                item("GPU") {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Color.accentColor.opacity(Tokens.Opacity.gpuShare))
                        .frame(width: 10, height: 6)
                }
            }
            if reserved {
                item("Reserved") {
                    Rectangle().fill(.primary).frame(width: 2, height: 10)
                }
            }
            item("Headroom") {
                RoundedRectangle(cornerRadius: 2).fill(Tokens.Hatch.line)
                    .frame(width: 10, height: 6)
            }
            Spacer(minLength: 0)
        }
        .font(Tokens.Font.Panel.small)
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .combine)
    }

    private func item(_ title: String, @ViewBuilder swatch: () -> some View) -> some View {
        HStack(spacing: 4) {
            swatch()
            Text(title)
        }
    }
}
