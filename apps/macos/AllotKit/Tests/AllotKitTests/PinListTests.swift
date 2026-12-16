import AllotContract
import Foundation
import Testing

@testable import AllotKit

// The Pinned jobs card's view model, and a settings state with kinds this build does not know.

private struct Loaded {
    let session: SettingsSession
    let client: FakeSettings
    let timers: FakeTimers
}

private let english = SettingsText.numbers(Locale(identifier: "en_US"))

private let job = #"cargo test --workspace|e:\work\app"#

@MainActor
private func loaded(_ edit: ([String: Any]) -> [String: Any] = { $0 }) async throws -> Loaded {
    let client = FakeSettings(state: try decodeState(edit(try stateObject())))
    let timers = FakeTimers()
    let session = SettingsSession(
        client: client, timers: timers, platform: .macos, readStopRecord: { nil })
    try await session.refresh()
    return Loaded(session: session, client: client, timers: timers)
}

@MainActor
private func pins(_ session: SettingsSession) throws -> PinListModel {
    try #require(session.setting("resize.pins") as? PinListModel)
}

/// Lets a save in flight finish, fires the burst timer, and lets that save finish.
@MainActor
private func fire(_ timers: FakeTimers) async {
    await settle()
    timers.fireAll()
    await settle()
}

/// The fixture with a setting of a control kind this build does not know, one of a known
/// control whose value is of a kind it does not know, and the setting each belongs with.
private func withUnknownKinds(_ object: [String: Any]) -> [String: Any] {
    var object = object
    func spec(_ key: String, _ control: [String: Any]) -> [String: Any] {
        [
            "key": key, "label": key, "help": "", "control": control, "advanced": false,
            "needs_restart": false, "platforms": [String](),
        ]
    }
    var state = object["spec"] as? [String: Any] ?? [:]
    var pages = state["pages"] as? [[String: Any]] ?? []
    var groups = pages[0]["groups"] as? [[String: Any]] ?? []
    var settings = groups[0]["settings"] as? [[String: Any]] ?? []
    settings.append(spec("future.gauge", ["kind": "gauge", "unit": "x"]))
    settings.append(spec("future.dial", ["kind": "switch", "default": false]))
    groups[0]["settings"] = settings
    pages[0]["groups"] = groups
    state["pages"] = pages
    object["spec"] = state
    var values = object["values"] as? [[String: Any]] ?? []
    values.append(["kind": "gauge_value", "key": "future.gauge", "value": [1, 2]])
    values.append(["kind": "dial_value", "key": "future.dial", "value": "high"])
    object["values"] = values
    return object
}

@MainActor
@Suite struct PinListTests {
    @Test func theFixtureLoadsItsPinWithCommandAndProject() async throws {
        let model = try pins(try await loaded().session)

        #expect(model.label == "Pinned jobs")
        #expect(model.rows.count == 1)
        let row = try #require(model.rows.first)
        #expect(row.job == job)
        #expect(row.command == "cargo test --workspace")
        #expect(row.project == "app")
        #expect(row.cores == 6)
        #expect(row.ramMb == nil)
        #expect(model.hasRam)
        #expect(!model.canReset)
    }

    @Test func aJobIsSplitAtItsLastBar() {
        #expect(PinListModel.split("a | b|/w/app").command == "a | b")
        #expect(PinListModel.split("a | b|/w/app").project == "app")
        #expect(PinListModel.split("make|").project.isEmpty)
        #expect(PinListModel.split("make").command == "make")
        #expect(PinListModel.split("make").project.isEmpty)
    }

    @Test func editingCoresSendsTheWholeListAfterTheBurst() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setCores(job, 4)
        #expect(model.rows[0].cores == 4)
        #expect(model.coresIssue(job) == nil)
        await fire(parts.timers)

        #expect(
            parts.client.patches.last?.changes
                == [Contract.setPins([Contract.pin(job: job, cores: 4)])])
    }

    @Test func editingRamKeepsTheCoresAndEditingCoresKeepsTheRam() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setRam(job, 4, in: NumberUnit.pinnedRam(nil))
        #expect(model.rows[0].ramMb == 4096)
        #expect(model.ramIssue(job) == nil)
        model.setCores(job, 4)
        await fire(parts.timers)

        #expect(
            parts.client.patches.last?.changes
                == [Contract.setPins([Contract.pin(job: job, cores: 4, ramMb: 4096)])])
    }

    @Test func anEmptiedRamBoxPinsTheCoresOnly() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)
        model.setRam(job, 1500, in: NumberUnit.memory[0])
        #expect(model.row(job)?.ramMb == 1500)

        model.setRam(job, nil, in: NumberUnit.memory[0])

        #expect(model.row(job)?.ramMb == nil)
        #expect(model.ramIssue(job) == nil)
    }

    @Test(arguments: [0.0, -2.0, Double.nan, Double.infinity])
    func aBadRamValueShowsTheIssueAndSendsNothing(ram: Double) async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setRam(job, ram, in: NumberUnit.memory[1])
        await fire(parts.timers)

        #expect(model.ramIssue(job) != nil)
        #expect(model.coresIssue(job) == nil)
        #expect(model.rows[0].ramMb == nil)
        #expect(parts.client.patches.isEmpty)
        model.setRam(job, nil, in: NumberUnit.memory[1])
        #expect(model.ramIssue(job) == nil)
    }

    @Test func aPinsRamShowsInItsBestUnitAndAnEmptyBoxInGigabytes() {
        #expect(NumberUnit.pinnedRam(6144).name == "GB")
        #expect(NumberUnit.pinnedRam(1500).name == "MB")
        #expect(NumberUnit.pinnedRam(nil).name == "GB")
    }

    @Test func removingAPinSendsTheListWithoutItAtOnce() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.remove(job)
        #expect(model.rows.isEmpty)
        await fire(parts.timers)

        #expect(parts.client.patches.last?.changes == [Contract.setPins([])])
    }

    @Test(arguments: [0.0, -2.0, Double.nan, Double.infinity])
    func aBadCoresValueShowsTheIssueAndSendsNothing(cores: Double) async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setCores(job, cores)
        await fire(parts.timers)

        #expect(model.coresIssue(job) != nil)
        #expect(model.rows[0].cores == 6)
        #expect(parts.client.patches.isEmpty)
    }

    @Test func theIssueReadsLikeAnyNumbersAndClearsOnAGoodValue() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setCores(job, 0)

        let issue = try #require(model.coresIssue(job))
        #expect(issueText(issue, number: english) == "Enter a number above 0.")
        model.setCores(job, 3.5)
        #expect(model.coresIssue(job) == nil)
        await fire(parts.timers)
        #expect(parts.client.patches.count == 1)
    }

    @Test func theSameCoresSendNothing() async throws {
        let parts = try await loaded()
        let model = try pins(parts.session)

        model.setCores(job, 6)
        await fire(parts.timers)

        #expect(parts.client.patches.isEmpty)
    }

    @Test func aRefusedSaveNamesThePinAndItsField() async throws {
        let model = try pins(try await loaded().session)

        #expect(
            model.describeProblem("resize.pins[0].cores", "must be above 0")
                == "Pin 1: Cores must be above 0")
        #expect(
            model.describeProblem("resize.pins[0].ram_mb", "must be above 0")
                == "Pin 1: RAM must be above 0")
        #expect(model.describeProblem("resize.pins", "is wrong") == "Pinned jobs is wrong")
    }

    @Test func theTextsNameTheRow() async throws {
        let row = try #require(try pins(try await loaded().session).rows.first)

        #expect(PinsText.removeName(row.command) == "Unpin cargo test --workspace")
        #expect(
            PinsText.rowName(row, cores: "6 cores") == "cargo test --workspace, app, 6 cores")
        #expect(
            PinsText.empty
                == "No job is pinned. Answer a resize with Pin, or run allot pins set.")
    }

    @Test func aSpecWithKindsThisBuildDoesNotKnowLoadsEverythingElse() async throws {
        let parts = try await loaded(withUnknownKinds)
        let session = parts.session

        #expect(session.status == .ready)
        #expect(session.setting("future.gauge") == nil)
        #expect(session.setting("future.dial") == nil)
        #expect(session.setting("admission.headroom_pct") is NumberModel)
        #expect(session.setting("estimates.lower") is SwitchModel)
        #expect(session.setting("classifier.rules") is RuleListModel)
        #expect(session.setting("resize.pins") is PinListModel)
    }

    @Test func anUnknownKindDecodesAsUnknown() throws {
        let state = try decodeState(withUnknownKinds(try stateObject()))

        #expect(state.values.contains { $0.key == nil && $0.data == nil })
        let controls = state.spec.pages.flatMap(\.groups).flatMap(\.settings).map(\.control)
        #expect(controls.contains(.unknown))
    }
}
