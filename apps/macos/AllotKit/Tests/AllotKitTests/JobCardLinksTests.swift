import AllotContract
import Foundation
import Testing

@testable import AllotKit

private let alice = "a1b2c3d4-0000-4000-8000-000000000001"

@MainActor
private final class FakeLinker: JobLinker {
    var name: String? = "Terminal"
    var bringOutcome = BringOutcome.shown
    var folderOutcome = FolderOutcome.opened
    private(set) var brought: [[UInt32]] = []
    private(set) var opened: [String] = []
    private(set) var nameLookups = 0

    func appName(chain: [HostProcess]) -> String? {
        nameLookups += 1
        return name
    }

    func bring(chain: [HostProcess]) async -> BringOutcome {
        brought.append(chain.map(\.pid))
        return bringOutcome
    }

    func openFolder(_ path: String) -> FolderOutcome {
        opened.append(path)
        return folderOutcome
    }
}

@MainActor
@Suite struct JobCardLinksTests {
    private static let terminalChain: [States.Object] = [
        ["pid": 100, "start_time": 1, "name": "bash", "exe": "/bin/bash"],
        [
            "pid": 40, "start_time": 1, "name": "Terminal",
            "exe": "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
        ],
    ]

    private static func state(
        chain: [States.Object] = terminalChain,
        sessionCwd: String? = "/Users/user/work/app",
        openable: Bool = true,
        queued: Bool = false
    ) throws -> UiState {
        var session = States.session(alice, cwd: sessionCwd)
        session["cwd_openable"] = openable
        var active = States.active(1, session: alice, label: "cargo test")
        active["host_chain"] = chain
        return try States.state(
            sessions: [session], active: queued ? [] : [active],
            queue: queued ? [States.queued(2, session: alice)] : [])
    }

    private static func model(
        _ state: UiState,
        linker: FakeLinker,
        clock: TestClock = TestClock()
    ) -> PanelModel {
        let model = PanelModel(now: clock.source)
        model.linker = linker
        model.apply(PollResult(status: .running, state: state), lastKnown: state)
        return model
    }

    private static func card(_ model: PanelModel) throws -> JobRow {
        try #require(model.snapshot.groups.first?.jobs.first)
    }

    @Test func activeJobWithAChainAndAnOpenableCwdHasBothLinks() throws {
        let row = try Self.card(Self.model(try Self.state(), linker: FakeLinker()))

        #expect(row.links == JobLinks(command: true, folder: true))
        #expect(row.hostChain.map(\.pid) == [100, 40])
        #expect(row.appName == "Terminal")
        #expect(row.note.isEmpty)
    }

    @Test func emptyChainOrClippedCwdLeavesPlainText() throws {
        let model = Self.model(try Self.state(chain: [], openable: false), linker: FakeLinker())

        #expect(try Self.card(model).links == JobLinks(command: false, folder: false))
    }

    @Test func cwdTakenFromTheLeaseIsNeverALink() throws {
        let row = try Self.card(
            Self.model(try Self.state(sessionCwd: nil, openable: false), linker: FakeLinker()))

        #expect(row.session.projectPath == "/Users/user/work/app")
        #expect(!row.session.cwdOpenable)
        #expect(!row.links.folder)
    }

    @Test func queuedJobHasOnlyTheFolderLink() throws {
        let row = try Self.card(Self.model(try Self.state(queued: true), linker: FakeLinker()))

        #expect(row.links == JobLinks(command: false, folder: true))
    }

    @Test func lastKnownJobHasNoCommandLink() throws {
        let state = try Self.state()
        let model = Self.model(state, linker: FakeLinker())

        model.apply(PollResult(status: .stopped, detail: "refused"), lastKnown: state)

        #expect(try Self.card(model).links == JobLinks(command: false, folder: true))
    }

    @Test func appNameIsLookedUpOncePerLease() throws {
        let linker = FakeLinker()
        let model = Self.model(try Self.state(), linker: linker)

        model.refresh()
        model.refresh()

        #expect(linker.nameLookups == 1)
    }

    @Test func showBringsTheChainForwardAndClosesALightDismissPanel() async throws {
        let linker = FakeLinker()
        let model = Self.model(try Self.state(), linker: linker)
        var closed = 0
        model.onLinkDone = { closed += 1 }

        await model.pressShow(1)?.value

        #expect(linker.brought == [[100, 40]])
        #expect(closed == 1)
        #expect(try Self.card(model).note.isEmpty)
    }

    @Test func successKeepsAPanelThatStaysOpen() async throws {
        let model = Self.model(try Self.state(), linker: FakeLinker())
        var closed = 0
        model.onLinkDone = { closed += 1 }
        model.toggleStayOpen()

        await model.pressShow(1)?.value
        model.togglePinned()
        model.pressOpenFolder(1)

        #expect(closed == 0)
    }

    @Test func goneAppShowsTheNoteAndTurnsTheCommandPlainUntilTheNextPoll() async throws {
        let linker = FakeLinker()
        linker.bringOutcome = .gone
        let state = try Self.state()
        let model = Self.model(state, linker: linker)
        var closed = 0
        var announced: [String] = []
        model.onLinkDone = { closed += 1 }
        model.onAnnounce = { announced.append($0) }
        model.setPanelOpen(true)

        await model.pressShow(1)?.value

        let row = try Self.card(model)
        #expect(row.note == "Terminal is no longer running")
        #expect(!row.links.command)
        #expect(closed == 0)
        #expect(announced == ["Terminal is no longer running"])
        model.apply(PollResult(status: .running, state: state), lastKnown: state)
        #expect(try Self.card(model).links.command)
    }

    @Test func noteGoesAfterFourSecondsAndASecondClickRestartsIt() async throws {
        let clock = TestClock()
        let linker = FakeLinker()
        linker.bringOutcome = .noWindow
        let model = Self.model(try Self.state(), linker: linker, clock: clock)

        await model.pressShow(1)?.value
        #expect(model.nextStopChange == .seconds(4))
        clock.advance(.seconds(3))
        await model.pressShow(1)?.value
        clock.advance(.seconds(3))
        model.refresh()
        #expect(try Self.card(model).note == "Terminal has no window to show")
        clock.advance(.seconds(1))
        model.refresh()

        #expect(try Self.card(model).note.isEmpty)
        #expect(model.nextStopChange == nil)
    }

    @Test func unknownAppNameFallsBackInTheNote() async throws {
        let linker = FakeLinker()
        linker.name = nil
        linker.bringOutcome = .noWindow
        let model = Self.model(try Self.state(), linker: linker)

        await model.pressShow(1)?.value

        #expect(try Self.card(model).appName == nil)
        #expect(try Self.card(model).note == "The app has no window to show")
    }

    @Test func openFolderOpensTheSessionCwdOrShowsWhyNot() throws {
        let linker = FakeLinker()
        let model = Self.model(try Self.state(), linker: linker)
        model.toggleStayOpen()

        model.pressOpenFolder(1)
        #expect(linker.opened == ["/Users/user/work/app"])
        linker.folderOutcome = .missing
        model.pressOpenFolder(1)
        #expect(try Self.card(model).note == "The folder app no longer exists")
        linker.folderOutcome = .failed
        model.pressOpenFolder(1)
        #expect(try Self.card(model).note == "Couldn't open app")
        linker.folderOutcome = .opened
        model.pressOpenFolder(1)

        #expect(try Self.card(model).note.isEmpty)
    }

    @Test func plainTextIgnoresPresses() async throws {
        let linker = FakeLinker()
        let model = Self.model(try Self.state(chain: [], openable: false), linker: linker)

        #expect(model.pressShow(1) == nil)
        model.pressOpenFolder(1)

        #expect(linker.brought.isEmpty)
        #expect(linker.opened.isEmpty)
    }

    @Test func linkWordsFollowTheMacOSDesign() {
        #expect(LinkText.show("iTerm2") == "Show iTerm2")
        #expect(LinkText.show(nil) == "Show App")
        #expect(
            LinkText.openFolderHint("/Users/me/Projects/allot", home: "/Users/me")
                == "Open in Finder, ~/Projects/allot")
        #expect(
            LinkText.openFolderHint("/Users/meg/x", home: "/Users/me/")
                == "Open in Finder, /Users/meg/x")
        #expect(LinkText.note(.shown, app: "Code").isEmpty)
        #expect(LinkText.note(.opened, folderName: "allot").isEmpty)
    }
}
