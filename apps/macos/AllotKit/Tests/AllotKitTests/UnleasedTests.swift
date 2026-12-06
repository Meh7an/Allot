import AllotContract
import Foundation
import Testing

@testable import AllotKit

@Suite struct UnleasedTests {
    private typealias Object = Edit.Object

    private func panel(
        _ state: UiState,
        status: ServiceStatus = .running
    ) -> PanelSnapshot {
        PanelSnapshot.from(status: status, state: state)
    }

    /// The fixture's sessions with `change` applied to the one at `index`.
    private func edited(
        editing index: Int,
        _ change: (inout Object) -> Void
    ) throws -> UiState {
        try Edit.state(Fixtures.state("unleased")) { object in
            var sessions = object["sessions"] as? [Object] ?? []
            change(&sessions[index])
            object["sessions"] = sessions
        }
    }

    @Test func noLeaseLineListsTheSessionsWithAnUnleasedNotice() throws {
        let snapshot = panel(try Fixtures.state("unleased"))

        #expect(snapshot.unleased == UnleasedLine(
            label: "No lease · 2",
            ids: "b81d44f0  7c19e2aa",
            usage: "",
            details: [
                "b81d44f0 · ml-trainer · about 3.5 cores for 4 min · python.exe "
                    + "· Claude was told",
                "7c19e2aa · about 2.3 cores for 1 min · Claude not told yet",
            ]))
        // The first session holds a lease and the other two have an open notice.
        #expect(snapshot.idle == nil)
    }

    @Test func aSingleSessionShowsItsUsage() throws {
        let state = try Edit.state(Fixtures.state("unleased")) { object in
            var sessions = object["sessions"] as? [Object] ?? []
            sessions.remove(at: 2)
            object["sessions"] = sessions
        }

        let line = try #require(panel(state).unleased)

        #expect(line.label == "No lease · 1")
        #expect(line.ids == "b81d44f0")
        #expect(line.usage == "3.3 cores · 5.0 GB")
        #expect(line.details.count == 1)
    }

    @Test func aSessionWithoutAnUnleasedNoticeStaysIdle() throws {
        let state = try edited(editing: 2) { $0["unleased"] = NSNull() }

        let snapshot = panel(state)

        #expect(snapshot.unleased?.ids == "b81d44f0")
        #expect(snapshot.idle == IdleLine(
            label: "Idle · 1", ids: "7c19e2aa", usage: "2.5 cores · 0.8 GB"))
    }

    @Test func lastKnownStateStillShowsTheLine() throws {
        let snapshot = panel(try Fixtures.state("unleased"), status: .stopped)

        #expect(snapshot.isLastKnown)
        #expect(snapshot.unleased?.label == "No lease · 2")
    }

    @Test func stripNamesTheGapsOfItsSession() throws {
        let snapshot = panel(try Fixtures.state("unleased"))

        let strip = snapshot.groups[0].jobs[0].session

        #expect(strip.shortId == "3f2a9c1e")
        #expect(strip.gaps == "Measurement may be incomplete: "
            + "pwsh.exe left the session's job, so what it starts is missed; "
            + "wsl.exe may run work outside the session")
    }

    @Test func stripGapsDropDuplicatesAndFallBackToGenericNames() throws {
        let state = try edited(editing: 0) { session in
            session["gaps"] = [
                ["cause": "no_holder_job"], ["cause": "left_job"], ["cause": "launcher"],
                ["cause": "no_holder_job"], ["cause": "teleport"],
            ]
        }

        let strip = panel(state).groups[0].jobs[0].session

        #expect(strip.gaps == "Measurement may be incomplete: "
            + "the session is not in a job, so work that leaves its tree is missed; "
            + "a process left the session's job, so what it starts is missed; "
            + "a launcher may run work outside the session; "
            + "allotd reports a cause this panel does not know")
    }

    @Test func stripHasNoGapsTextWithoutGaps() throws {
        let snapshot = PanelSnapshot.from(
            status: .running, state: try Fixtures.state("busy"))

        #expect(snapshot.groups.flatMap(\.jobs).allSatisfy { $0.session.gaps.isEmpty })
    }

    @Test func unknownNoticeKindAndGapCauseDecodeAsUnknown() throws {
        let text = try #require(
            String(data: Fixtures.data("ui-state-unleased.json"), encoding: .utf8))
        let changed = text
            .replacingOccurrences(of: #""kind": "unleased_load""#, with: #""kind": "rescheduled""#)
            .replacingOccurrences(of: #""cause": "left_job""#, with: #""cause": "teleport""#)

        let state = try JSONDecoder().decode(UiState.self, from: Data(changed.utf8))

        #expect(state.sessions[0].gaps.map(\.cause) == [.unknown, .launcher])
        #expect(state.sessions[1].unleased?.kind == .unknown)
        #expect(state.sessionNotices.map(\.kind) == [.unknown, .unknown])
    }
}
