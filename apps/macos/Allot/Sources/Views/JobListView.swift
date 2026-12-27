import AllotContract
import AllotKit
import AppKit
import SwiftUI

/// What a card's button does; the panel model and the app supply it.
@MainActor
struct CardActions {
    let kill: (Int64) -> Void
    let remove: (Int64) -> Void
    let answer: (Int64, ResizeAnswer) -> Void
    let cancelConfirm: (Int64) -> Void
    let show: (Int64) -> Void
    let openFolder: (Int64) -> Void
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
/// waits. Rows enter and leave by their height and opacity over 240 ms, or crossfade under
/// Reduce Motion; Recently finished and the empty line wait for the rows leaving before them.
/// Cards carry the row keys a
/// notification's Show scrolls to.
struct JobListView: View {
    let snapshot: PanelSnapshot
    let banner: ServiceBanner?
    let update: AppUpdateView
    let actions: CardActions

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
                GroupHeading(group: group, isFirstRow: isFirstRow(group))
                    .listRow(rowTransition)
                ForEach(group.jobs) { job in
                    JobCardView(job: job, isLastKnown: snapshot.isLastKnown, actions: actions)
                        .id(NotificationText.jobTarget(job.id))
                        .listRow(rowTransition)
                }
            }
            if let idle = snapshot.idle {
                IdleLineView(idle: idle)
                    .listRow(rowTransition)
            }
            if let unleased = snapshot.unleased {
                UnleasedLineView(line: unleased)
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
                    .listRow(reduceMotion ? .crossfade : .revealAfterLeaving)
            }
            if snapshot.showNothing {
                Text("No jobs running or waiting.")
                    .font(Tokens.Font.Panel.detail)
                    .foregroundStyle(Tokens.Fg.muted)
                    .linePadding()
                    .listRow(reduceMotion ? .crossfade : .revealAfterLeaving)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // The first row's gap is not wanted under the header.
        .padding(.top, -Tokens.Size.Panel.gap)
        .padding(.horizontal, Tokens.Size.Panel.padding)
        // With reduced motion the crossfade is the transition's own, and the rows around it take
        // their new places at once.
        .animation(reduceMotion ? nil : Tokens.Motion.cardLeave, value: rowKeys)
    }

    private var rowTransition: AnyTransition {
        reduceMotion ? .crossfade : .reveal
    }

    private func isFirstRow(_ group: JobGroup) -> Bool {
        banner == nil && !update.inPanel && group.id == snapshot.groups.first?.id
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
}

/// A section's heading: its state icon and its name.
private struct Heading: View {
    let text: String
    let symbol: String
    let colour: Color

    var body: some View {
        HStack(spacing: Tokens.Space.s6) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(colour)
            Text(text)
                .font(Tokens.Font.Panel.heading)
                .monospacedDigit()
                .foregroundStyle(Tokens.Fg.muted)
        }
        .padding(.horizontal, Tokens.Space.s8)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

private struct GroupHeading: View {
    let group: JobGroup

    /// Under the header a heading needs less room than after a card.
    let isFirstRow: Bool

    var body: some View {
        Heading(text: group.heading, symbol: symbol, colour: colour)
            .padding(.top, isFirstRow ? Tokens.Space.s2 : Tokens.Space.s4)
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

/// The shared card frame: the card fill and radius, with a border only under Increase Contrast.
private struct CardFrame: ViewModifier {
    @Environment(\.colorSchemeContrast) private var contrast

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: PanelLook.cardRadius)
        content
            .background(Tokens.Surface.card)
            .clipShape(shape)
            .overlay {
                if contrast == .increased {
                    shape.strokeBorder(Tokens.Border.card, lineWidth: Tokens.Size.Border.hc)
                }
            }
    }
}

extension View {
    func cardFrame() -> some View {
        modifier(CardFrame())
    }

    /// The place of a plain line between the cards: Idle, No lease and the empty line.
    fileprivate func linePadding() -> some View {
        padding(.top, Tokens.Space.s2)
            .padding(.horizontal, Tokens.Space.s8)
    }
}

private struct SessionStripView: View {
    let strip: SessionStrip
    let isLink: Bool
    let openFolder: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(strip.shortId)
                .font(Tokens.Font.Panel.id)
                .foregroundStyle(Tokens.Fg.default)
            CardLink(
                isLink: isLink, name: strip.project,
                action: LinkText.openFolderHint(strip.projectPath), tooltip: strip.projectPath,
                verticalInset: 1, perform: openFolder
            ) { isHighlighted in
                Text(strip.project)
                    .font(Tokens.Font.Panel.detail)
                    .foregroundStyle(isHighlighted ? Tokens.Fg.default : Tokens.Fg.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(strip.usage)
                .font(Tokens.Font.Panel.detail)
                .monospacedDigit()
                .lineLimit(1)
                // The project gives way first.
                .layoutPriority(1)
            if !strip.gaps.isEmpty {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Status.waiting)
                    .help(strip.gaps)
                    .accessibilityLabel(strip.gaps)
            }
        }
        .foregroundStyle(Tokens.Fg.muted)
        .padding(.horizontal, Tokens.Space.s12)
        .padding(.vertical, Tokens.Space.s6)
        .background(Tokens.Surface.strip)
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
                .foregroundStyle(Tokens.Fg.default)
                .lineLimit(1)
                .truncationMode(.tail)
            if !idle.usage.isEmpty {
                Text(idle.usage)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
            }
        }
        .foregroundStyle(Tokens.Fg.muted)
        .linePadding()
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
                .foregroundStyle(Tokens.Fg.default)
                .lineLimit(1)
                .truncationMode(.tail)
            if !line.usage.isEmpty {
                Text(line.usage)
                    .font(Tokens.Font.Panel.detail)
                    .monospacedDigit()
            }
        }
        .foregroundStyle(Tokens.Fg.muted)
        .linePadding()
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
            Heading(
                text: "Recently finished", symbol: "checkmark", colour: Tokens.Status.running)
                .padding(.top, Tokens.Space.s4)
            rows
        }
    }

    private var rows: some View {
        VStack(spacing: 0) {
            ForEach(lines) { line in
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        Text(line.command)
                            .font(Tokens.Font.Panel.command)
                            .foregroundStyle(Tokens.Fg.default)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .help(line.command)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Text(line.shortId)
                            .font(Tokens.Font.Panel.id)
                        Text(line.meta)
                            .font(Tokens.Font.Panel.detail)
                            .monospacedDigit()
                            .lineLimit(1)
                    }
                    // The job's median and max, under the run, when the job has them.
                    if !line.stats.isEmpty {
                        Text(line.stats)
                            .font(Tokens.Font.Panel.small)
                            .monospacedDigit()
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .help(line.stats)
                    }
                }
                .padding(.vertical, line.stats.isEmpty ? 0 : Tokens.Space.s8)
                .frame(minHeight: 36)
                .overlay(alignment: .top) {
                    if line.id > 0 {
                        Rectangle()
                            .fill(Tokens.Border.separator)
                            .frame(height: 0.5)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
        .foregroundStyle(Tokens.Fg.muted)
        .padding(.horizontal, Tokens.Space.s12)
        .cardFrame()
    }
}

/// One job: the session strip, the row with its tile, command, chip and action, the detail
/// line, the bar or a benchmark's stepper, and a resized job's answers. An ended or last known
/// card mutes its command; the detail line and the frozen bar say which it is.
private struct JobCardView: View {
    // Lines the detail, the bar and the stepper up with the command, past the tile.
    private static let inset: CGFloat = Tokens.Size.tile + Tokens.Space.s8

    let job: JobRow
    let isLastKnown: Bool
    let actions: CardActions

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let card = job.card
        VStack(alignment: .leading, spacing: 0) {
            SessionStripView(
                strip: job.session, isLink: job.links.folder,
                openFolder: { actions.openFolder(job.id) }
            )
            .contextMenu { menu }
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 8) {
                    ProcessTile(card: card)
                    CardLink(
                        isLink: job.links.command, name: job.command,
                        action: LinkText.show(job.appName), tooltip: job.command,
                        verticalInset: 2, perform: { actions.show(job.id) }
                    ) { _ in
                        Text(job.command)
                            .font(Tokens.Font.Panel.command)
                            .foregroundStyle(
                                card.isEnded || isLastKnown ? Tokens.Fg.muted : Tokens.Fg.default)
                            .strikethrough(card.isStruck)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .contextMenu { menu }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    ClassChip(card: card)
                    if card.isAutomatic {
                        AutoChip()
                    }
                    CardActionView(
                        id: job.id, card: card, label: job.actionLabel, actions: actions)
                }
                .frame(minHeight: Tokens.Size.Button.row)
                // With reduced motion the action only fades, and the row takes its new width
                // at once.
                .animation(
                    reduceMotion ? nil : CardActionView.morph(to: card.action),
                    value: card.action)
                .animation(
                    reduceMotion ? nil : CardActionView.morph(to: .none),
                    value: card.isSending || card.isEnded)
                VStack(alignment: .leading, spacing: 0) {
                    if job.note.isEmpty {
                        DetailLine(card: card, isLastKnown: isLastKnown)
                    } else {
                        LinkNoteLine(note: job.note)
                    }
                    if card.barTone != .none {
                        EdgeBar(fraction: card.barFraction, tone: card.barTone)
                            .padding(.top, 7)
                    }
                    if let steps = card.steps {
                        BenchmarkStepper(steps: steps)
                            .padding(.top, Tokens.Space.s8)
                    }
                    if let strip = card.answers {
                        AnswerStripView(id: job.id, strip: strip, actions: actions)
                            .padding(.top, Tokens.Space.s8)
                    }
                }
                .padding(.leading, Self.inset)
                .padding(.trailing, Tokens.Space.s8)
            }
            .padding(EdgeInsets(top: 4, leading: 12, bottom: 10, trailing: 6))
        }
        .cardFrame()
        .contextMenu { menu }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(job.command)
    }

    // The links carry the menu too, so VoiceOver's VO-Shift-M finds it from either. Items that
    // cannot act stay in place, greyed out.
    @ViewBuilder private var menu: some View {
        Button(LinkText.show(job.appName)) {
            actions.show(job.id)
        }
        .disabled(!job.links.command)
        Button(LinkText.openFolder) {
            actions.openFolder(job.id)
        }
        .disabled(!job.links.folder)
        Divider()
        Button(LinkText.copyCommand) {
            Self.copy(job.command)
        }
        Button(LinkText.copyFolderPath) {
            Self.copy(job.session.projectPath)
        }
        .disabled(!job.session.cwdOpenable)
    }

    private static func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}

/// A failed link's note in the detail line's place: a warning glyph and why.
private struct LinkNoteLine: View {
    let note: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12))
                .foregroundStyle(Tokens.Status.waiting)
                .accessibilityHidden(true)
            Text(note)
                .foregroundStyle(Tokens.Fg.default)
                .lineLimit(1)
                .truncationMode(.tail)
                .help(note)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(Tokens.Font.Panel.detail)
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
        .frame(minHeight: Tokens.Size.Chip.height)
        .background(
            Capsule().fill(card.isBenchmark ? Tokens.Status.benchmark : Tokens.Surface.chip))
        .fixedSize()
        .help(card.chipTooltip)
    }
}

/// The Auto chip of an automatic lease: outlined, beside the filled class chip.
private struct AutoChip: View {
    var body: some View {
        Text(JobCard.autoChip)
            .font(Tokens.Font.Panel.chip)
            .foregroundStyle(Tokens.Fg.muted)
            .padding(.horizontal, 7)
            .frame(minHeight: Tokens.Size.Chip.height)
            .overlay(
                Capsule(style: .circular).strokeBorder(Tokens.Border.chipOutline, lineWidth: 1))
            .fixedSize()
            .help(JobCard.autoTooltip)
            .accessibilityLabel(JobCard.autoName)
    }
}

/// The detail line: the semibold start, the detail and the time; a benchmark's or a resized
/// job's line has a leading icon and wraps.
private struct DetailLine: View {
    let card: JobCard
    let isLastKnown: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            switch card.icon {
            case .timer:
                Image(systemName: "timer")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Status.benchmark)
                    .accessibilityHidden(true)
            case .check:
                Image(systemName: "checkmark")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Tokens.Status.running)
                    .accessibilityHidden(true)
            case .resize:
                Image(systemName: "arrow.up.and.down")
                    .font(.system(size: 12))
                    .foregroundStyle(Tokens.Fg.muted)
                    .accessibilityHidden(true)
            case .none:
                EmptyView()
            }
            Text("\(strong)\(card.detail)")
                .foregroundStyle(detailColour)
                .lineLimit(card.icon == .none ? 1 : nil)
                .truncationMode(.tail)
                .fixedSize(horizontal: false, vertical: card.icon != .none)
                .help(card.detailTooltip)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !card.time.isEmpty {
                Text(card.time)
                    .monospacedDigit()
                    .foregroundStyle(timeColour)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .font(Tokens.Font.Panel.detail)
    }

    private var strong: Text {
        Text(card.strong)
            .fontWeight(.semibold)
            .foregroundStyle(Tokens.Fg.default)
    }

    // A benchmark's status line is what its card is about, so it reads at full strength.
    private var detailColour: Color {
        if card.detailIsDanger {
            return Tokens.Status.danger
        }
        return card.isBenchmark && card.icon != .none ? Tokens.Fg.default : Tokens.Fg.muted
    }

    // Kill?'s countdown belongs to its red line; a last known wait is no longer a warning.
    private var timeColour: Color {
        if card.action == .confirm {
            return Tokens.Status.danger
        }
        return card.timeIsWarning && !isLastKnown ? Tokens.Status.waiting : Tokens.Fg.muted
    }
}
