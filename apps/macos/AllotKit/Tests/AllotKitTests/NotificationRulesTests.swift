import AllotContract
import Foundation
import Testing

@testable import AllotKit

private typealias Object = Edit.Object

private let cargoSession = "3f2a9c1e-1111-4000-8000-000000000000"

/// The macOS fixture with the given recent runs and notices, its running job estimated at
/// `estSecs` (granted 300 s before the state's time).
private func state(
    estSecs: Int = 1800,
    recent: [Object] = [],
    notices: [Object] = [],
    sessionNotices: [Object] = []
) throws -> UiState {
    try Edit.state(Fixtures.state("macos")) { object in
        Edit.estimate(&object, "active", 0, secs: estSecs)
        object["recent"] = recent
        object["notices"] = notices
        object["session_notices"] = sessionNotices
    }
}

private func run(
    _ lease: Int64,
    _ command: String,
    cause: String = "released",
    noise: Bool = false
) -> Object {
    var run: Object = [
        "command": command, "cwd": "/Users/user/code/allot",
        "declared": [
            "cores": 4.0, "ram_mb": 2048, "gpu_pct": 0.0, "vram_mb": 0, "est_secs": 60,
        ],
        "end_cause": cause, "ended_at_ms": Handoff.nowMs - 1000, "lease_id": lease,
        "session": cargoSession, "started_at_ms": Handoff.nowMs - 293_000,
    ]
    if noise {
        run["noise"] = [
            "avg_cpu_pct": 1.8, "avg_gpu_pct": 0.0, "peak_cpu_pct": 6.2, "peak_gpu_pct": 0.0,
            "quiet_at_start": true,
        ]
    }
    return run
}

private func notice(_ lease: Int64, cause: String = "killed") -> Object {
    [
        "cause": cause, "command": "cargo build --release", "ended_at_ms": Handoff.nowMs,
        "lease_id": lease, "session": cargoSession,
    ]
}

private let trainerSession = "b81d44f0-5a3e-4d2b-9c61-0e7f2a9d3c15"

/// An unleased-load notice of the trainer session: busy for 4 min at about 3.5 cores.
private func unleasedNotice(_ id: Int64, kind: String = "unleased_load") -> Object {
    let atMs = 1_792_824_540_000
    return [
        "id": id, "session": trainerSession, "kind": kind, "at_ms": atMs,
        "delivered_at_ms": NSNull(), "lease": NSNull(),
        "load": [
            "since_ms": atMs - 240_000, "cores": 3.5,
            "busiest": ["pid": 30412, "name": "python", "exe": NSNull(), "bound": false],
        ],
    ]
}

private var withUnleased: NotificationToggles {
    var toggles = everything
    toggles.unleasedLoad = true
    return toggles
}

private var everything: NotificationToggles {
    var toggles = NotificationToggles()
    toggles.jobFinished = true
    toggles.killedOutsidePanel = true
    return toggles
}

@MainActor
@Suite struct NotificationRulesTests {
    private let clock = TestClock()

    private func rules() -> NotificationRules {
        NotificationRules(now: clock.source)
    }

    private func observe(
        _ rules: NotificationRules,
        _ live: UiState?,
        status: ServiceStatus = .running,
        toggles: NotificationToggles = everything,
        panelOpen: Bool = false
    ) -> NotificationUpdate {
        rules.observe(
            status: status, live: live, lastKnown: live, toggles: toggles, panelOpen: panelOpen)
    }

    @Test func firstStateIsABaseline() throws {
        let rules = rules()
        let busy = try state(
            estSecs: 100, recent: [run(40, "cargo test")], notices: [notice(41)])

        #expect(observe(rules, busy) == .none)
        #expect(observe(rules, busy) == .none)
    }

    @Test func runningLongNotifiesOnce() throws {
        let rules = rules()
        _ = observe(rules, try state())

        let update = observe(rules, try state(estSecs: 100))
        let again = observe(rules, try state(estSecs: 100))

        let message = try #require(update.show.first)
        #expect(update.show.count == 1)
        #expect(message.kind == .runningLong)
        #expect(message.title == "python train.py --device mps is running long")
        #expect(message.body == "5:00 so far against a ~1:40 estimate · b81d44f0 · ml-trainer")
        #expect(message.buttons == [.show])
        #expect(message.target == "job:71")
        #expect(again == .none)
    }

    @Test func openPanelSilencesButCountsTheEventAsSeen() throws {
        let rules = rules()
        _ = observe(rules, try state())

        #expect(observe(rules, try state(estSecs: 100), panelOpen: true) == .none)
        #expect(observe(rules, try state(estSecs: 100)) == .none)
    }

    @Test func serviceStopNotifiesOnceAndIsWithdrawnWhenBack() throws {
        let rules = rules()
        let live = try state()
        _ = observe(rules, live)

        let first = rules.observe(
            status: .stopped, live: nil, lastKnown: live, toggles: everything, panelOpen: false)
        let second = rules.observe(
            status: .stopped, live: nil, lastKnown: live, toggles: everything, panelOpen: false)
        let back = observe(rules, live)

        #expect(second == .none)
        let message = try #require(first.show.first)
        #expect(message.tag == "service")
        #expect(message.buttons == [.startService, .openLogs])
        #expect(message.body ==
            "Heavy commands now run unchecked. \(live.sessions.count) Claude sessions are "
            + "connected.")
        #expect(back.withdraw == ["service"])
    }

    @Test func chosenStopStaysSilent() throws {
        let rules = rules()
        let live = try state()
        _ = observe(rules, live)
        rules.expectStop()
        clock.advance(.seconds(2))

        for _ in 0..<3 {
            #expect(observe(rules, nil, status: .stopped) == .none)
        }
    }

    @Test func aStopWhileAnUpdateInstallsStaysSilent() throws {
        let rules = rules()
        let installing = try updating(state(), "installing", announce: nil)
        _ = observe(rules, installing)

        let stopped = rules.observe(
            status: .stopped, live: nil, lastKnown: installing, toggles: everything,
            panelOpen: false)
        #expect(stopped == .none)
    }

    @Test func aNewReleaseNotifiesOnceAndIsAnnouncedUntilAllotdAsksNoMore() throws {
        let rules = rules()
        let offered = try updating(state(), "available", announce: "0.3.0")

        let first = observeUpdate(rules, offered)
        let again = observeUpdate(rules, offered)
        let heard = observeUpdate(rules, try updating(state(), "available", announce: nil))

        let message = try #require(first.show.first)
        #expect(message.kind == .updateAvailable)
        #expect(message.title == "Allot 0.3.0 is available")
        #expect(message.buttons == [.update])
        #expect(first.announce == "0.3.0")
        #expect(again.show.isEmpty && again.announce == "0.3.0")
        #expect(heard == .none)
    }

    @Test func aReleaseSeenInTheOpenPanelIsAnnouncedWithoutANotification() throws {
        let rules = rules()
        let offered = try updating(state(), "available", announce: "0.3.0")

        let update = observeUpdate(rules, offered, panelOpen: true)

        #expect(update.show.isEmpty)
        #expect(update.announce == "0.3.0")
    }

    @Test func anAppThatCannotNotifyLeavesTheAnnouncementToAnother() throws {
        let offered = try updating(state(), "available", announce: "0.3.0")
        var off = everything
        off.updateAvailable = false

        let toggled = observeUpdate(rules(), offered, toggles: off)
        let denied = observeUpdate(rules(), offered, notificationsOff: true)
        // The app already has the release its service lacks.
        let current = observeUpdate(rules(), offered, appVersion: "0.3.0")

        #expect(toggled.announce == nil && toggled.show.isEmpty)
        #expect(denied.announce == nil && denied.show.isEmpty)
        #expect(current.announce == nil && current.show.isEmpty)
    }

    @Test func theUpdateNotificationIsWithdrawnWhenTheUpdateRunsOrIsDone() throws {
        let rules = rules()
        _ = observeUpdate(rules, try updating(state(), "available", announce: "0.3.0"))

        let installing = observeUpdate(rules, try updating(state(), "installing", announce: nil))
        let done = observeUpdate(rules, try updating(state(), "up_to_date", announce: nil))

        #expect(installing.withdraw == ["update-available"])
        #expect(done == .none)
    }

    private func updating(
        _ state: UiState,
        _ updateState: String,
        announce: String?
    ) throws -> UiState {
        try Edit.state(state) { object in
            object["update"] = [
                "installed": "0.2.0", "state": updateState, "latest": "0.3.0",
                "checked_at_ms": NSNull(), "release_url": NSNull(), "reason": NSNull(),
                "notes": [String](), "announce": announce.map { $0 as Any } ?? NSNull(),
            ] as Object
        }
    }

    private func observeUpdate(
        _ rules: NotificationRules,
        _ live: UiState,
        toggles: NotificationToggles = everything,
        panelOpen: Bool = false,
        appVersion: String = "0.2.0",
        notificationsOff: Bool = false
    ) -> NotificationUpdate {
        rules.observe(
            status: .running, live: live, lastKnown: live, toggles: toggles,
            panelOpen: panelOpen, appVersion: ServiceVersion(appVersion),
            notificationsOff: notificationsOff)
    }

    @Test func finishesWithinAMinuteMerge() throws {
        let rules = rules()
        _ = observe(rules, try state())

        let one = observe(rules, try state(recent: [run(40, "cargo test")]))
        clock.advance(.seconds(20))
        let two = observe(
            rules, try state(recent: [run(41, "go vet ./..."), run(40, "cargo test")]))
        clock.advance(.seconds(61))
        let later = observe(rules, try state(recent: [
            run(42, "npm test"), run(41, "go vet ./..."), run(40, "cargo test"),
        ]))

        #expect(one.show.map(\.title) == ["cargo test finished"])
        #expect(one.show.first?.tag == "done-1")
        #expect(one.show.first?.body.hasPrefix("4:52 · 3f2a9c1e · allot") == true)
        #expect(two.show.map(\.title) == ["2 jobs finished"])
        #expect(two.show.first?.body == "cargo test and go vet ./...")
        #expect(two.show.first?.tag == "done-1")
        #expect(later.show.map(\.tag) == ["done-2"])
        #expect(later.show.first?.title == "npm test finished")
    }

    @Test func benchmarkFinishedAndKilledRunsDoNotCountAsFinishes() throws {
        let rules = rules()
        _ = observe(rules, try state())

        let update = observe(rules, try state(recent: [
            run(50, "cargo bench", noise: true), run(51, "cargo build", cause: "killed"),
        ]))

        #expect(update.show.map(\.kind) == [.benchmarkFinished])
        #expect(update.show.first?.title == "Benchmark finished in 4:52")
        #expect(update.show.first?.body ==
            "Background noise avg 1.8%, peak 6.2% CPU · cargo bench")
    }

    @Test func killsFromOutsideNotifyButThePanelsOwnDoNot() throws {
        let rules = rules()
        _ = observe(rules, try state())
        rules.noteLocalKill(61)

        let update = observe(rules, try state(notices: [
            notice(61), notice(60), notice(62, cause: "removed"),
        ]))

        #expect(update.show.map(\.tag) == ["killed-60"])
        #expect(update.show.first?.body == "Killed from the command line · Claude was notified")
    }

    @Test func workWithNoLeaseIsOffByDefault() {
        #expect(!NotificationToggles().unleasedLoad)
        #expect(!everything.unleasedLoad)
    }

    @Test func unleasedNoticeNotifiesOncePerNotice() throws {
        let rules = rules()
        _ = observe(rules, try state(), toggles: withUnleased)

        let update = observe(
            rules, try state(sessionNotices: [unleasedNotice(5)]), toggles: withUnleased)
        let again = observe(
            rules, try state(sessionNotices: [unleasedNotice(5)]), toggles: withUnleased)
        let next = observe(
            rules, try state(sessionNotices: [unleasedNotice(6), unleasedNotice(5)]),
            toggles: withUnleased)

        let message = try #require(update.show.first)
        #expect(update.show.count == 1)
        #expect(message.kind == .unleasedLoad)
        #expect(message.tag == "unleased-5")
        #expect(message.title == "b81d44f0 is busy with no lease")
        #expect(message.body == "About 3.5 cores for 4 min · python · ml-trainer")
        #expect(message.buttons.isEmpty)
        #expect(message.target == nil)
        #expect(again == .none)
        #expect(next.show.map(\.tag) == ["unleased-6"])
    }

    @Test func unleasedNoticesOfTheBaselineNeverNotify() throws {
        let rules = rules()
        let first = try state(sessionNotices: [unleasedNotice(5)])

        #expect(observe(rules, first, toggles: withUnleased) == .none)
        #expect(observe(rules, first, toggles: withUnleased) == .none)
    }

    @Test func unleasedNoticeWithTheToggleOffOrOfAnUnknownKindIsSkipped() throws {
        let rules = rules()
        _ = observe(rules, try state(), toggles: withUnleased)

        let off = observe(rules, try state(sessionNotices: [unleasedNotice(5)]))
        // allotd keeps listing its recent notices, so notice 5 stays in the list.
        let unknown = observe(
            rules,
            try state(sessionNotices: [unleasedNotice(6, kind: "rescheduled"), unleasedNotice(5)]),
            toggles: withUnleased)

        #expect(off == .none)
        #expect(unknown == .none)
        // Notice 5 counted as seen while the toggle was off.
        #expect(observe(
            rules, try state(sessionNotices: [unleasedNotice(5)]), toggles: withUnleased) == .none)
    }

    @Test func toggleOffCountsAsSeen() throws {
        let rules = rules()
        _ = observe(rules, try state())
        let quiet = NotificationToggles()

        #expect(observe(rules, try state(recent: [run(40, "cargo test")]), toggles: quiet) ==
            .none)
        #expect(observe(rules, try state(recent: [run(40, "cargo test")])) == .none)
    }

    @Test func handoffSamplesCoverEveryKind() throws {
        let samples = try Handoff.notifications()

        #expect(samples.map(\.kind) == [
            .serviceStopped, .runningLong, .benchmarkFinished, .jobFinished, .jobFinished,
            .killedOutsidePanel,
        ])
        #expect(samples[4].title == "3 jobs finished")
        #expect(samples[4].body == "cargo build --release, pnpm --filter web vite build "
            + "--mode production and 1 more")
    }
}
