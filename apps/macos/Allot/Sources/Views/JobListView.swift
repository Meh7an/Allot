import AllotContract
import AllotKit
import SwiftUI

/// What a card's button does; the panel model and the app supply it.
@MainActor
struct CardActions {
    let kill: (Int64) -> Void
    let remove: (Int64) -> Void
    let answer: (Int64, ResizeAnswer) -> Void
    let cancelConfirm: (Int64) -> Void
    let startService: () -> Void
    let updateService: () -> Void
    let updateApp: () -> Void
    let setLaunchAtLogin: (Bool) -> Void
    let openLoginItems: () -> Void
    let openNotificationSettings: () -> Void
    let finishFirstRun: () -> Void
}

/// The service-down banner, the update banner, the groups with one card per job, then the idle
/// line, the No lease line, the first-run card, and Recently finished while nothing runs or
/// waits. Rows enter and leave by their height and opacity over 240 ms; Recently finished and
/// the empty line wait for the rows leaving before them. Cards carry the row keys a
/// notification's Show scrolls to.
struct JobListView: View {
    let snapshot: PanelSnapshot
    let banner: ServiceBanner?
    let update: AppUpdateView
    let actions: CardActions

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let banner {
                ServiceBannerView(
                    banner: banner, startService: actions.startService,
                    updateService: actions.updateService)
                    .listRow(rowTransition)
            }
            if update.inPanel {
                UpdateBannerView(view: update, updateApp: actions.updateApp)
                    .listRow(rowTransition)
            }
            ForEach(snapshot.groups) { group in
                GroupHeading(group: group)
                    .opacity(dimming)
                    .listRow(rowTransition)
                ForEach(group.jobs) { job in
                    JobCardView(job: job, actions: actions)
                        .opacity(dimming)
                        .id(NotificationText.jobTarget(job.id))
                        .listRow(rowTransition)
                }
            }
            if let idle = snapshot.idle {
                IdleLineView(idle: idle)
                    .opacity(dimming)
                    .listRow(rowTransition)
            }
            if let unleased = snapshot.unleased {
                UnleasedLineView(line: unleased)
                    .opacity(dimming)
                    .listRow(rowTransition)
            }
            if let welcome = snapshot.welcome {
                WelcomeCardView(
                    card: welcome, setLaunchAtLogin: actions.setLaunchAtLogin,
                    openLoginItems: actions.openLoginItems,
                    openNotificationSettings: actions.openNotificationSettings,
                    done: actions.finishFirstRun)
                    .listRow(rowTransition)
            }
            if !snapshot.recent.isEmpty {
                RecentView(lines: snapshot.recent)
                    .id(NotificationText.recentTarget)
                    .listRow(reduceMotion ? .opacity : .revealAfterLeaving)
            }
            if snapshot.showNothing {
                Text("No jobs running or waiting.")
                    .font(Tokens.Font.Panel.detail)
                    .foregroundStyle(.secondary)
                    .padding(EdgeInsets(top: 4, leading: 6, bottom: 2, trailing: 6))
                    .listRow(reduceMotion ? .opacity : .revealAfterLeaving)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // The first row's gap is not wanted under the header.
        .padding(EdgeInsets(top: -Tokens.Size.Panel.gap, leading: 8, bottom: 8, trailing: 8))
        .animation(Tokens.Motion.cardLeave, value: rowKeys)
    }

    // With reduced motion rows only fade, and the height changes once.
    private var rowTransition: AnyTransition {
        reduceMotion ? .opacity : .reveal
    }

    // Every row the list shows, in order, so any entering or leaving row animates.
    private var rowKeys: [String] {
        var keys: [String] = banner == nil ? [] : ["banner"]
        if update.inPanel {
            keys.append("update")
        }
        for group in snapshot.groups {
            keys.append("group:\(group.kind)")
            keys += group.jobs.map { NotificationText.jobTarget($0.id) }
        }
        if snapshot.idle != nil {
            keys.append("idle")
        }
        if snapshot.unleased != nil {
            keys.append("unleased")
        }
        if snapshot.welcome != nil {
            keys.append("welcome")
        }
        if !snapshot.recent.isEmpty {
            keys.append(NotificationText.recentTarget)
        }
        if snapshot.showNothing {
            keys.append("nothing")
        }
        return keys
    }

    // Last known jobs show dimmed under the banner, which keeps its full colour. With Increase
    // Contrast they stay at full strength: the caption says what they are.
    private var dimming: Double {
        snapshot.isLastKnown && contrast != .increased ? Tokens.lastKnownOpacity : 1
    }
}

private struct GroupHeading: View {
    let group: JobGroup

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(colour)
            Text(group.heading)
                .font(Tokens.Font.Panel.heading)
                .monospacedDigit()
                .foregroundStyle(.secondary)
        }
        .padding(EdgeInsets(top: 6, leading: 6, bottom: 0, trailing: 6))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var symbol: String {
        switch group.kind {
        case .benchmark: "timer"
        case .running: "play.circle.fill"
        case .waiting: "clock"
        }
    }

    private var colour: Color {
        switch group.kind {
        case .benchmark: Tokens.Status.benchmark
        case .running: Tokens.Status.running
        case .waiting: Tokens.Status.waiting
        }
    }
}

/// The shared card frame: background, 1 pt border and radius 6.
private struct CardFrame: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background(Tokens.Surface.card)
            .clipShape(RoundedRectangle(cornerRadius: Tokens.cardRadius))
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.cardRadius)
                    .strokeBorder(Tokens.Border.card, lineWidth: 1))
    }
}

extension View {
    func cardFrame() -> some View {
        modifier(CardFrame())
    }
}

private struct SessionStripView: View {
    let strip: SessionStrip

    var body: some View {
        HStack(spacing: 8) {
            Text(strip.shortId)
                .font(Tokens.Font.Panel.id)
            Text(strip.project)
                .font(Tokens.Font.Panel.detail)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .help(strip.projectPath)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(strip.usage)
                .font(Tokens.Font.Panel.detail)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .lineLimit(1)
            if !strip.gaps.isEmpty {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Status.waiting)
                    .help(strip.gaps)
                    .accessibilityLabel(strip.gaps)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 5)
        .background(Tokens.Surface.strip)
        .overlay(alignment: .bottom) {
            Rectangle()
                .fill(Tokens.Border.card)
                .frame(height: 1)
        }
    }
}

private struct IdleLineView: View {
    let idle: IdleLine

    var body: some View {
        HStack(spacing: 8) {
            Text(idle.label)
                .font(Tokens.Font.Panel.detail)
                .monospacedDigit()
            Text(idle.ids)
                .font(Tokens.Font.Panel.id)
                .lineLimit(1)
                .truncationMode(.tail)
            if !idle.usage.isEmpty {
                Text(idle.usage)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
            }
        }
        .foregroundStyle(.secondary)
        .padding(EdgeInsets(top: 4, leading: 6, bottom: 2, trailing: 6))
        .accessibilityElement(children: .combine)
    }
}

/// The `No lease` line: a warning glyph and the label in the waiting colour, the IDs, and the
/// usage of a single session. Each session's details are its tooltip and spoken text.
private struct UnleasedLineView: View {
    let line: UnleasedLine

    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 14))
                Text(line.label)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
            }
            .foregroundStyle(Tokens.Status.waiting)
            Text(line.ids)
                .font(Tokens.Font.Panel.id)
                .lineLimit(1)
                .truncationMode(.tail)
            if !line.usage.isEmpty {
                Text(line.usage)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
            }
        }
        .foregroundStyle(.secondary)
        .padding(EdgeInsets(top: 4, leading: 6, bottom: 2, trailing: 6))
        .help(line.details.joined(separator: "\n"))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(line.label): \(line.details.joined(separator: "; "))")
    }
}

/// The Recently finished heading and one card of 36 pt rows.
private struct RecentView: View {
    let lines: [RecentLine]

    // One view, so it enters and leaves as one row with one scroll target.
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Size.Panel.gap) {
            heading
            rows
        }
    }

    private var heading: some View {
        HStack(spacing: 6) {
            Image(systemName: "checkmark.circle")
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(Tokens.Status.running)
            Text("Recently finished")
                .font(Tokens.Font.Panel.heading)
                .foregroundStyle(.secondary)
        }
        .padding(EdgeInsets(top: 6, leading: 6, bottom: 0, trailing: 6))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var rows: some View {
        VStack(spacing: 0) {
            ForEach(lines) { line in
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        Text(line.command)
                            .font(Tokens.Font.Panel.command)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .help(line.command)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Text(line.shortId)
                            .font(Tokens.Font.Panel.id)
                            .foregroundStyle(.secondary)
                        Text(line.meta)
                            .font(Tokens.Font.Panel.detail)
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    // The job's median and max, under the run, when the job has them.
                    if !line.stats.isEmpty {
                        Text(line.stats)
                            .font(Tokens.Font.Panel.small)
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .help(line.stats)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, line.stats.isEmpty ? 0 : 8)
                .frame(minHeight: 36)
                .overlay(alignment: .top) {
                    if line.id > 0 {
                        Rectangle()
                            .fill(Tokens.Border.separator)
                            .frame(height: 1)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
        .cardFrame()
    }
}

/// One job: the session strip, the row with its tile, command, chip and action, the detail
/// line, a benchmark's stepper, and the edge bar along the bottom.
private struct JobCardView: View {
    let job: JobRow
    let actions: CardActions

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast

    // An ended card's words say it has ended, so Increase Contrast keeps it at full strength.
    private var endedOpacity: Double {
        job.card.isEnded && contrast != .increased ? Tokens.endedOpacity : 1
    }

    var body: some View {
        let card = job.card
        VStack(alignment: .leading, spacing: 0) {
            SessionStripView(strip: job.session)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 8) {
                    ProcessTile(card: card)
                        .opacity(endedOpacity)
                    Text(job.command)
                        .font(Tokens.Font.Panel.command)
                        .strikethrough(card.isStruck)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .help(job.command)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .opacity(endedOpacity)
                    ClassChip(card: card)
                        .opacity(endedOpacity)
                    if card.isAutomatic {
                        AutoChip()
                            .opacity(endedOpacity)
                    }
                    CardActionView(id: job.id, card: card, actions: actions)
                }
                .frame(minHeight: 32)
                // With reduced motion the action only fades, and the row takes its new width
                // at once.
                .animation(
                    reduceMotion ? nil : CardActionView.morph(to: card.action),
                    value: card.action)
                .animation(
                    reduceMotion ? nil : CardActionView.morph(to: .none),
                    value: card.isSending || card.isEnded)
                DetailLine(card: card)
                    .padding(EdgeInsets(top: 0, leading: 28, bottom: 0, trailing: 8))
                if let strip = card.answers {
                    AnswerStripView(id: job.id, strip: strip, actions: actions)
                        .padding(EdgeInsets(top: 2, leading: 20, bottom: 0, trailing: 8))
                }
                if let steps = card.steps {
                    BenchmarkStepper(steps: steps)
                        .padding(EdgeInsets(top: 8, leading: 28, bottom: 0, trailing: 8))
                }
            }
            .padding(EdgeInsets(top: 4, leading: 12, bottom: 10, trailing: 4))
        }
        .overlay(alignment: .bottom) {
            EdgeBar(fraction: card.barFraction, tone: card.barTone)
        }
        .cardFrame()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(job.command)
    }
}

private struct ClassChip: View {
    let card: JobCard

    var body: some View {
        HStack(spacing: 3) {
            if card.isBenchmark {
                Image(systemName: "timer")
                    .font(.system(size: 10, weight: .semibold))
            }
            Text(card.chip)
                .font(Tokens.Font.Panel.chip)
        }
        .foregroundStyle(card.isBenchmark ? Tokens.Status.onBenchmark : Tokens.chipText)
        .padding(EdgeInsets(top: 0, leading: card.isBenchmark ? 5 : 8, bottom: 0, trailing: 8))
        .frame(minHeight: 18)
        .background(
            Capsule().fill(card.isBenchmark ? Tokens.Status.benchmark : Tokens.Surface.chip))
        .fixedSize()
        .help(card.chipTooltip)
    }
}

/// The Auto chip of an automatic lease, in the class chip's own look.
private struct AutoChip: View {
    var body: some View {
        Text(JobCard.autoChip)
            .font(Tokens.Font.Panel.chip)
            .foregroundStyle(Tokens.chipText)
            .padding(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
            .frame(minHeight: 18)
            .background(Capsule().fill(Tokens.Surface.chip))
            .fixedSize()
            .help(JobCard.autoTooltip)
            .accessibilityLabel(JobCard.autoName)
    }
}

/// The detail line: the semibold start, the detail and the time; a benchmark's or a resized
/// job's line has a leading icon and wraps.
private struct DetailLine: View {
    let card: JobCard

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            switch card.icon {
            case .timer:
                Image(systemName: "timer")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Status.benchmark)
                    .accessibilityHidden(true)
            case .check:
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Status.running)
                    .accessibilityHidden(true)
            case .resize:
                Image(systemName: "arrow.up.and.down")
                    .font(.system(size: 12))
                    .foregroundStyle(Color.secondary)
                    .accessibilityHidden(true)
            case .none:
                EmptyView()
            }
            Text("\(strong)\(card.detail)")
                .foregroundStyle(card.detailIsDanger ? Tokens.Status.danger : Color.secondary)
                .lineLimit(card.icon == .none ? 1 : nil)
                .truncationMode(.tail)
                .fixedSize(horizontal: false, vertical: card.icon != .none)
                .help(card.detailTooltip)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !card.time.isEmpty {
                Text(card.time)
                    .monospacedDigit()
                    .foregroundStyle(card.timeIsWarning ? Tokens.Status.waiting : Color.secondary)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .font(Tokens.Font.Panel.detail)
    }

    private var strong: Text {
        Text(card.strong)
            .fontWeight(.semibold)
            .foregroundStyle(.primary)
    }
}
