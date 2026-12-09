import AllotContract
import Foundation
import Testing

@testable import AllotKit

// The resize line and the answer strip of a running card, the answers a panel model keeps per
// job, and `POST /leases/{id}/answer`.

/// A running cargo job (8 cores asked, 3.5 held, at least 2) that allotd resized two minutes
/// before the shown moment, changed by the arguments.
private func resized(
    from: Double = 8,
    to: Double = 3.5,
    cause: String? = "measured_below",
    measured: Double? = 2.6,
    hold: String? = nil,
    minCores: Double? = 2,
    asked: Double? = 8,
    benchmark: Bool = false,
    stop: StopView? = nil,
    answer: AnswerView? = nil,
    lastKnown: Bool = false
) throws -> JobCard {
    let state = try resizedState(
        from: from, to: to, cause: cause, measured: measured, hold: hold, minCores: minCores,
        asked: asked, benchmark: benchmark)
    return .forActive(
        state.active[0], nowMs: Handoff.nowMs, lastKnown: lastKnown, stop: stop, answer: answer)
}

private func resizedState(
    from: Double = 8,
    to: Double = 3.5,
    cause: String? = "measured_below",
    measured: Double? = 2.6,
    hold: String? = nil,
    minCores: Double? = 2,
    asked: Double? = 8,
    benchmark: Bool = false
) throws -> UiState {
    let base = benchmark
        ? try Handoff.state(bench: "run") : try Handoff.state(run: ["cargo"])
    return try Edit.state(base) { object in
        Edit.lease(&object, "active", 0) { lease in
            var profile = lease["profile"] as? Edit.Object ?? [:]
            profile["cores"] = to
            lease["profile"] = profile
            lease["asked_cores"] = asked.map { $0 as Any } ?? NSNull()
            lease["min_cores"] = minCores.map { $0 as Any } ?? NSNull()
            lease["resize_hold"] = hold.map { $0 as Any } ?? NSNull()
            if let cause {
                lease["resizes"] = [
                    [
                        "at_ms": Handoff.nowMs - 120_000, "from_cores": from, "to_cores": to,
                        "cause": cause, "measured_cores": measured.map { $0 as Any } ?? NSNull(),
                    ] as Edit.Object,
                ]
            }
        }
    }
}

@Suite struct ResizeCardTests {
    private static let base = "cargo 18244 · 3.5 of 8 cores · 4 GB"

    @Test func aLoweredRunShowsTheChangeAndWhatItUsed() throws {
        let card = try resized()

        #expect(card.detail == "Lowered 8 → 3.5 cores · used ~2.6")
        #expect(card.icon == .resize)
        #expect(card.detailTooltip == "\(Self.base)\nLowered by allotd 2 min ago")
        #expect(card.action == .kill)
    }

    @Test func withoutAMeasurementTheUsedPartIsLeftOut() throws {
        let card = try resized(measured: nil)

        #expect(card.detail == "Lowered 8 → 3.5 cores")
    }

    @Test func aRaisedRunSaysRaised() throws {
        let card = try resized(from: 3.5, to: 8, cause: "measured_above", measured: 7.9)

        #expect(card.detail == "Raised 3.5 → 8 cores · used ~7.9")
        #expect(card.detailTooltip.hasSuffix("\nRaised by allotd 2 min ago"))
    }

    @Test(arguments: ["asked_more", "kept", "pinned", "something_new"])
    func anyOtherCauseSaysResizedWithoutAStrip(cause: String) throws {
        let card = try resized(cause: cause)

        #expect(card.detail == "Resized 8 → 3.5 cores")
        #expect(card.detailTooltip.hasSuffix("\nResized by allotd 2 min ago"))
        #expect(card.answers == nil)
    }

    @Test func aHeldRunSaysKeptAndHasNoStrip() throws {
        let card = try resized(hold: "held")

        #expect(card.detail == "Kept at 3.5 cores")
        #expect(card.detailTooltip == "\(Self.base)\nallotd no longer resizes this run")
        #expect(card.icon == .resize)
        #expect(card.answers == nil)
    }

    @Test func aPinnedRunSaysPinnedAndHasNoStrip() throws {
        let card = try resized(hold: "pinned")

        #expect(card.detail == "Pinned at 3.5 cores")
        #expect(card.detailTooltip == "\(Self.base)\nEvery run of this job reserves 3.5 cores")
        #expect(card.answers == nil)
    }

    @Test func aHoldWithoutAResizeStillShowsTheLine() throws {
        let card = try resized(cause: nil, hold: "pinned")

        #expect(card.detail == "Pinned at 3.5 cores")
    }

    @Test func anUnknownHoldSaysResizedAndHasNoStrip() throws {
        let card = try resized(hold: "something_new")

        #expect(card.detail == "Resized 8 → 3.5 cores")
        #expect(card.answers == nil)
    }

    @Test func anUnknownHoldWithoutAResizeShowsNothing() throws {
        let card = try resized(cause: nil, hold: "something_new")

        #expect(card.detail == "cargo 18244 · 3.5 of 8 cores · 4 GB")
        #expect(card.icon == .none)
    }

    @Test func aRunNeverResizedKeepsItsUsualLine() throws {
        let card = try resized(cause: nil, asked: nil)

        #expect(card.detail == "cargo 18244 · 3.5 cores · 4 GB")
        #expect(card.detailTooltip == card.detail)
        #expect(card.icon == .none)
        #expect(card.answers == nil)
    }

    @Test func theStripHasMoreKeepAndPinWithTheirNamesAndTooltips() throws {
        let strip = try #require(try resized().answers)

        #expect(strip.buttons.map(\.label) == ["More", "Keep", "Pin 8 cores"])
        #expect(strip.buttons.map(\.answer) == [.more, .keep, .pin])
        #expect(strip.more?.name == "More cores for cargo")
        #expect(
            strip.more?.tooltip
                == "Grow to 8 cores as room allows, and stop resizing this run")
        #expect(strip.keep.name == "Keep cargo at 8 cores")
        #expect(
            strip.keep.tooltip == "Go back to 8 cores as room allows, and stop resizing this run")
        #expect(strip.pin.name == "Pin cargo to 8 cores")
        #expect(
            strip.pin.tooltip == "Every run of this job reserves 8 cores and is never lowered")
    }

    @Test func aRaisedRunKeepsGoingBackToWhatItHadBefore() throws {
        let strip = try #require(
            try resized(from: 3.5, to: 6, cause: "measured_above", asked: 8).answers)

        #expect(strip.keep.name == "Keep cargo at 3.5 cores")
        #expect(strip.keep.tooltip.hasPrefix("Go back to 3.5 cores"))
    }

    @Test func moreIsHiddenWhenTheJobHoldsWhatItAsked() throws {
        let strip = try #require(try resized(asked: 3.5).answers)

        #expect(strip.more == nil)
        #expect(strip.buttons.map(\.label) == ["Keep", "Pin 3.5 cores"])
    }

    @Test func withoutAskedCoresTheJobHoldsWhatItAsked() throws {
        let strip = try #require(try resized(asked: nil).answers)

        #expect(strip.more == nil)
    }

    @Test func aMeasuredRaiseAlsoGetsTheStrip() throws {
        #expect(try resized(cause: "measured_above").answers != nil)
    }

    @Test func theStripNeedsAMinimumToLowerTo() throws {
        #expect(try resized(minCores: nil).answers == nil)
    }

    @Test func aBenchmarkHasNoResizeLineAndNoStrip() throws {
        let card = try resized(benchmark: true)

        #expect(card.isBenchmark)
        #expect(card.answers == nil)
        #expect(card.icon != .resize)
    }

    @Test func lastKnownStateHasNoResizeLineAndNoStrip() throws {
        let card = try resized(lastKnown: true)

        #expect(card.answers == nil)
        #expect(card.icon == .none)
        #expect(card.action == .none)
    }

    @Test(arguments: [StopPhase.confirming, .sending, .failed])
    func aKillUnderWayHasNoResizeLineAndNoStrip(phase: StopPhase) throws {
        let stop = StopView(kind: .kill, phase: phase, secondsLeft: 3, message: "no")

        let card = try resized(stop: stop)

        #expect(card.answers == nil)
        #expect(card.icon == .none)
        #expect(!card.detail.hasPrefix("Lowered"))
    }

    @Test func aKillThatEndedHasNoResizeLineAndNoStrip() throws {
        let stop = StopView(kind: .kill, phase: .ended, endedAtMs: Handoff.nowMs)

        let card = try resized(stop: stop)

        #expect(card.strong == "Stopped")
        #expect(card.answers == nil)
    }

    @Test func anAnswerOnItsWayHidesTheStripAndTheKill() throws {
        let card = try resized(answer: AnswerView(phase: .sending))

        #expect(card.detail == "Answering…")
        #expect(card.detailTooltip.isEmpty)
        #expect(card.icon == .resize)
        #expect(card.answers == nil)
        #expect(card.action == .none)
        #expect(card.actionName.isEmpty)
    }

    @Test func aRefusedAnswerSaysWhyInRedAndBringsTheStripBack() throws {
        let reason = "lease 42 already holds 8 cores; ask for more than that"
        let card = try resized(answer: AnswerView(phase: .failed, message: reason))

        #expect(card.detail == "Not answered: \(reason)")
        #expect(card.detailTooltip == card.detail)
        #expect(card.detailIsDanger)
        #expect(card.announcement == "cargo not answered: \(reason)")
        #expect(card.answers != nil)
        #expect(card.action == .kill)
    }

    @Test func theNextStateReadsTheHoldAnAnswerLeft() throws {
        let card = try resized(hold: "held", answer: nil)

        #expect(card.detail == "Kept at 3.5 cores")
        #expect(card.announcement.isEmpty)
    }

    @Test func withoutAProcessTheLabelNamesTheJob() throws {
        let state = try Edit.state(try resizedState()) { object in
            Edit.job(&object, "active", 0) { $0["process"] = NSNull() }
        }

        let strip = try #require(
            JobCard.forActive(state.active[0], nowMs: Handoff.nowMs, lastKnown: false).answers)

        #expect(strip.keep.name == "Keep cargo build --release at 8 cores")
    }
}

/// Answers every answer with one result and records them.
actor FakeAnswerer: JobAnswerer {
    private let result: AnswerResult
    private(set) var answered: [Int64] = []
    private(set) var answers: [ResizeAnswer] = []

    init(_ result: AnswerResult) {
        self.result = result
    }

    func answer(_ lease: Int64, _ answer: ResizeAnswer) async throws -> AnswerResult {
        answered.append(lease)
        answers.append(answer)
        return result
    }
}

@MainActor
@Suite struct ResizeAnswerModelTests {
    private let cargo = Handoff.leaseId("cargo")

    private func loadedModel(_ result: AnswerResult) throws -> (PanelModel, FakeAnswerer) {
        let model = PanelModel(now: TestClock().source)
        let answerer = FakeAnswerer(result)
        model.answerer = answerer
        let state = try resizedState()
        model.apply(PollResult(status: .running, state: state), lastKnown: state)
        return (model, answerer)
    }

    private func cardOf(_ model: PanelModel) -> JobCard {
        model.snapshot.groups[0].jobs[0].card
    }

    @Test func anAnswerShowsAnsweringThenPollsAtOnce() async throws {
        let (model, answerer) = try loadedModel(AnswerResult(answered: true, cores: 3.5))
        var done: [Int64] = []
        model.onAnswerDone = { lease, _, _ in done.append(lease) }
        model.setPanelOpen(true)
        var spoken: [String] = []
        model.onAnnounce = { spoken.append($0) }

        let sending = model.pressAnswer(cargo, .keep)

        #expect(cardOf(model).detail == "Answering…")
        #expect(cardOf(model).answers == nil)
        await sending?.value

        #expect(await answerer.answered == [cargo])
        #expect(await answerer.answers == [.keep])
        #expect(done == [cargo])
        #expect(spoken.contains("cargo kept at 3.5 cores"))
        // Nothing is held: the line reads what the state says until the next poll.
        #expect(cardOf(model).detail == "Lowered 8 → 3.5 cores · used ~2.6")
    }

    @Test func aSecondPressWhileSendingDoesNothing() async throws {
        let (model, answerer) = try loadedModel(AnswerResult(answered: true, cores: 8))

        let first = model.pressAnswer(cargo, .pin)
        #expect(model.pressAnswer(cargo, .keep) == nil)
        await first?.value

        #expect(await answerer.answers == [.pin])
    }

    @Test func aRefusalStaysUntilTheNextAnswer() async throws {
        let reason = "lease 42 already holds 8 cores; ask for more than that"
        let (model, _) = try loadedModel(.refused(reason))

        await model.pressAnswer(cargo, .more)?.value

        #expect(cardOf(model).detail == "Not answered: \(reason)")
        #expect(cardOf(model).detailIsDanger)
        #expect(cardOf(model).answers != nil)

        let again = model.pressAnswer(cargo, .keep)
        #expect(cardOf(model).detail == "Answering…")
        await again?.value
    }

    @Test func aRefusalGoesWhenTheJobLeaves() async throws {
        let (model, _) = try loadedModel(.refused("no"))
        await model.pressAnswer(cargo, .more)?.value

        let after = try Handoff.state()
        model.apply(PollResult(status: .running, state: after), lastKnown: after)
        let back = try resizedState()
        model.apply(PollResult(status: .running, state: back), lastKnown: back)

        #expect(cardOf(model).detail == "Lowered 8 → 3.5 cores · used ~2.6")
    }

    @Test func announcesWhatEachAnswerDid() {
        let taken = AnswerResult(answered: true, cores: 10)

        #expect(taken.announcement(.keep, name: "cargo") == "cargo kept at 10 cores")
        #expect(taken.announcement(.pin, name: "cargo") == "cargo pinned to 10 cores")
        #expect(taken.announcement(.more, name: "cargo") == "cargo grew to 10 cores")
    }

    @Test func aKillInProgressBlocksAnAnswer() throws {
        let (model, _) = try loadedModel(AnswerResult(answered: true, cores: 3.5))
        model.pressKill(cargo)

        #expect(model.pressAnswer(cargo, .keep) == nil)
        #expect(cardOf(model).action == .confirm)
    }

    @Test func anAnswerOnItsWayBlocksAKill() throws {
        let (model, _) = try loadedModel(AnswerResult(answered: true, cores: 3.5))
        let sending = model.pressAnswer(cargo, .keep)

        #expect(model.pressKill(cargo) == nil)
        #expect(!model.isConfirming)
        #expect(cardOf(model).action == .none)
        withExtendedLifetime(sending) {}
    }

    @Test func withoutAnAnswererNothingIsSent() throws {
        let model = PanelModel(now: TestClock().source)
        let state = try resizedState()
        model.apply(PollResult(status: .running, state: state), lastKnown: state)

        #expect(model.pressAnswer(cargo, .keep) == nil)
        #expect(cardOf(model).detail == "Lowered 8 → 3.5 cores · used ~2.6")
    }
}

private func answerClient(
    _ handler: @escaping FakeTransport.Handler
) throws -> (DaemonClient, FakeTransport, TemporaryHome) {
    let home = try TemporaryHome()
    try home.write("secret-token\n", to: home.data.tokenFile)
    let transport = FakeTransport(handler)
    let client = DaemonClient(port: 47999, tokenFile: home.data.tokenFile, transport: transport)
    return (client, transport, home)
}

@Suite struct DaemonAnswerTests {
    @Test func theAnswerPostsOnlyTheAnswerWithTheToken() async throws {
        let body = try Fixtures.data("answer-response-more.json")
        let (client, transport, home) = try answerClient { _ in (200, body) }

        _ = try await client.answer(42, .keep)

        let request = try #require(transport.requests.first)
        #expect(request.httpMethod == "POST")
        #expect(request.url?.absoluteString == "http://127.0.0.1:47999/leases/42/answer")
        #expect(request.url?.query == nil)
        #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer secret-token")
        let sent = request.httpBody.map { String(decoding: $0, as: UTF8.self) }
        #expect(sent == #"{"answer":"keep"}"#)
        withExtendedLifetime(home) {}
    }

    @Test func aTakenAnswerCarriesTheLeasesCoresNow() async throws {
        let body = try Fixtures.data("answer-response-more.json")
        let (client, _, home) = try answerClient { _ in (200, body) }

        let result = try await client.answer(44, .more)

        #expect(result == AnswerResult(answered: true, cores: 10))
        withExtendedLifetime(home) {}
    }

    @Test func aPinAnswerIsReadToo() async throws {
        let body = try Fixtures.data("answer-response-pin.json")
        let (client, _, home) = try answerClient { _ in (200, body) }

        #expect(try await client.answer(44, .pin).answered)
        withExtendedLifetime(home) {}
    }

    @Test(arguments: [403, 404, 409, 422])
    func aRefusalGivesTheBodyAsTheReason(status: Int) async throws {
        let text = "lease 42 already holds 8 cores; ask for more than that\n"
        let (client, _, home) = try answerClient { _ in (status, Data(text.utf8)) }

        let result = try await client.answer(42, .more)

        #expect(result == .refused("lease 42 already holds 8 cores; ask for more than that"))
        withExtendedLifetime(home) {}
    }

    @Test func anEmptyRefusalStillSaysSomething() async throws {
        let (client, _, home) = try answerClient { _ in (409, Data()) }

        #expect(try await client.answer(42, .more) == .refused("the service refused"))
        withExtendedLifetime(home) {}
    }

    @Test func aStoppedServiceIsNotRunning() async throws {
        let (client, _, home) = try answerClient { _ in throw URLError(.cannotConnectToHost) }

        #expect(try await client.answer(42, .keep) == .refused("the service is not running"))
        withExtendedLifetime(home) {}
    }

    @Test func unreadableAnswerIsRefused() async throws {
        let (client, _, home) = try answerClient { _ in (200, Data("{}".utf8)) }

        #expect(
            try await client.answer(42, .keep)
                == .refused("the service's answer could not be read"))
        withExtendedLifetime(home) {}
    }

    @Test func missingTokenSendsNothing() async throws {
        let home = try TemporaryHome()
        let transport = FakeTransport { _ in (200, Data()) }
        let client = DaemonClient(
            port: 47999, tokenFile: home.data.tokenFile, transport: transport)

        let result = try await client.answer(42, .keep)

        #expect(!result.answered)
        #expect(transport.requests.isEmpty)
    }
}
