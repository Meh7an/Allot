import AllotContract
import Foundation
import Testing

@testable import AllotKit

private let checkedAtMs: Int64 = 1_792_824_720_000

private func status(
    _ state: String,
    latest: String? = "0.7.0",
    installed: String = "0.6.0",
    reason: String? = nil,
    notes: [String] = []
) throws -> UpdateStatus {
    let object: [String: Any] = [
        "installed": installed, "state": state,
        "latest": latest.map { $0 as Any } ?? NSNull(),
        "checked_at_ms": checkedAtMs, "release_url": NSNull(),
        "reason": reason.map { $0 as Any } ?? NSNull(),
        "notes": notes, "announce": NSNull(),
    ]
    return try JSONDecoder().decode(
        UpdateStatus.self, from: JSONSerialization.data(withJSONObject: object))
}

private func view(
    _ update: UpdateStatus?,
    app: String = "0.6.0",
    service: ServiceStatus = .running,
    run: AppUpdateRun? = nil,
    press: UpdateCheckPress = UpdateCheckPress()
) -> AppUpdateView {
    AppUpdateView.from(
        status: service, update: update, appVersion: ServiceVersion(app), run: run,
        press: press,
        now: Date(timeIntervalSince1970: Double(checkedAtMs) / 1000),
        timeZone: .gmt, locale: Locale(identifier: "en_US"))
}

@Suite struct AppUpdateViewTests {
    @Test func aNewerReleaseIsOfferedInThePanelWithUpdateAndCheckNow() throws {
        let shown = view(try status("available"))

        #expect(shown.title == "Allot 0.7.0 is available")
        #expect(shown.inPanel && shown.canUpdate && shown.canCheck)
        #expect(shown.updateButton == "Update")
        #expect(shown.checkButton == "Check now")
        #expect(shown.version == ServiceVersion("0.7.0"))
        #expect(shown.checked.hasPrefix("Last checked "))
    }

    @Test func aBetaAppIsOfferedTheNextBetaAndThenTheStableRelease() throws {
        for latest in ["0.7.0-beta.2", "0.7.0"] {
            let update = try status("checking", latest: latest, installed: "0.7.0-beta.1")
            let shown = view(update, app: "0.7.0-beta.1")

            #expect(shown.title == "Allot \(latest) is available")
            #expect(shown.version == ServiceVersion(latest))
        }
        let older = view(
            try status("up_to_date", latest: "0.6.0", installed: "0.7.0-beta.1"),
            app: "0.7.0-beta.1")
        #expect(older.title == "Allot 0.7.0-beta.1 is up to date")
    }

    @Test func anAppBehindItsServiceIsOfferedTheReleaseToo() throws {
        let shown = view(try status("up_to_date", installed: "0.7.0"))

        #expect(shown.title == "Allot 0.7.0 is available")
        #expect(shown.inPanel && shown.canUpdate)
    }

    @Test func aCurrentAppLeavesAnOlderServiceToUpdateService() throws {
        let shown = view(try status("available"), app: "0.7.0")

        #expect(shown.title == "Allot 0.7.0 is up to date")
        #expect(!shown.inPanel)
        #expect(shown.updateButton.isEmpty)
    }

    @Test func checkingKeepsTheOfferWithoutUpdate() throws {
        let checking = view(try status("checking"))
        let pressed = view(try status("available"), press: UpdateCheckPress(pending: true))

        for shown in [checking, pressed] {
            #expect(shown.title == "Allot 0.7.0 is available")
            #expect(shown.inPanel && !shown.canUpdate && !shown.canCheck)
            #expect(shown.checkButton == "Checking…")
        }
    }

    @Test func aFailedInstallOffersToTryAgain() throws {
        let shown = view(try status("install_failed", reason: "no space left"))

        #expect(shown.title == "The update to 0.7.0 did not finish")
        #expect(shown.detail == "No space left.")
        #expect(shown.updateButton == "Try again")
        #expect(shown.failed && shown.inPanel && shown.canUpdate)
    }

    @Test func anInstallUnderWayElsewhereShowsUpdating() throws {
        let shown = view(try status("installing"))

        #expect(shown.title == "Updating to 0.7.0…")
        #expect(shown.updateButton == AppUpdateView.updating)
        #expect(shown.inPanel && !shown.canUpdate && shown.checkButton.isEmpty)
    }

    @Test func otherStatesShowInSettingsOnly() throws {
        let cases: [(UpdateStatus, String)] = [
            (try status("up_to_date", latest: "0.6.0"), "Allot 0.6.0 is up to date"),
            (try status("unchecked", latest: nil), "Not checked for updates yet"),
            (try status("checking", latest: nil), "Checking for updates…"),
            (try status("check_failed", latest: nil, reason: "offline"),
             "Could not check for updates"),
            (try status("disabled"), "Update checks are off"),
        ]
        for (update, title) in cases {
            let shown = view(update)

            #expect(shown.title == title)
            #expect(!shown.inPanel && shown.updateButton.isEmpty, "\(title)")
        }
        #expect(view(try status("disabled")).checkButton.isEmpty)
        #expect(view(try status("check_failed", latest: nil, reason: "offline")).detail
            == "Offline.")
    }

    @Test func theNotesShowUntilTheAppIsTheServicesVersion() throws {
        let update = try status(
            "up_to_date", latest: "0.7.0", installed: "0.7.0",
            notes: ["Allot.app did not take the update"])

        #expect(view(update).notes == "Allot.app did not take the update")
        #expect(view(update, app: "0.7.0").notes.isEmpty)
    }

    @Test func aStoppedServiceOrABuildWithoutAVersionShowsNothing() throws {
        #expect(view(try status("available"), service: .stopped) == .hidden)
        #expect(view(nil) == .hidden)
        #expect(view(try status("available"), app: "") == .hidden)
    }

    @Test func theAppsOwnRunShowsEvenWithTheServiceDown() throws {
        let version = try #require(ServiceVersion("0.7.0"))
        let updating = view(
            nil, service: .stopped, run: AppUpdateRun(version: version, phase: .updating))
        let failed = view(
            try status("available"),
            run: AppUpdateRun(version: version, phase: .failed("allot.zip is broken")))

        #expect(updating.title == "Updating to 0.7.0…")
        #expect(updating.inPanel && !updating.canUpdate)
        #expect(failed.title == "The update to 0.7.0 did not finish")
        #expect(failed.detail == "allot.zip is broken.")
        #expect(failed.canUpdate && failed.failed)
    }

    @Test func aHandOverSaysWhatToDo() throws {
        let version = try #require(ServiceVersion("0.7.0"))
        let handOver = HandOver(
            reason: "the administrator prompt was cancelled",
            app: URL(fileURLWithPath: "/tmp/Allot.app"),
            page: try #require(URL(string: "https://example.com")), appManagement: true)

        let shown = view(
            try status("available"),
            run: AppUpdateRun(version: version, phase: .handedOver(handOver)))

        #expect(shown.title == "Install Allot 0.7.0 by hand")
        #expect(shown.detail == "The administrator prompt was cancelled. Quit Allot, then drag "
            + "the new app into Applications.")
        #expect(shown.handOver == handOver)
        #expect(shown.updateButton == "Try again")
    }

    @Test func anOldRunGivesWayToANewerRelease() throws {
        let version = try #require(ServiceVersion("0.7.0"))

        let shown = view(
            try status("available", latest: "0.8.0"),
            run: AppUpdateRun(version: version, phase: .failed("offline")))

        #expect(shown.title == "Allot 0.8.0 is available")
    }
}

/// Answers every check with one refusal or none.
private struct FixedChecker: UpdateChecker {
    let problem: String?

    func checkForUpdate() async throws -> String? {
        problem
    }
}

@MainActor
@Suite struct UpdatePressTests {
    @Test func aRefusedCheckSaysWhyUntilTheStateMovesOn() async throws {
        let model = PanelModel()
        model.appVersion = ServiceVersion("0.2.0")
        model.updateChecker = FixedChecker(problem: "update checks are off")
        let idle = try Fixtures.state("idle")
        model.apply(PollResult(status: .running, state: idle), lastKnown: idle)

        await model.pressCheckForUpdate()?.value

        #expect(model.updateView.detail == "Update checks are off.")
        let busy = try Fixtures.state("busy")
        model.apply(PollResult(status: .running, state: busy), lastKnown: busy)
        #expect(model.updateView.detail.isEmpty)
        #expect(model.updateView.title == "Allot 0.3.0 is available")
    }

    @Test func checkNowAndTheAnnouncementGoToTheServicesRoutes() async throws {
        let home = try TemporaryHome()
        try home.write("t", to: home.data.tokenFile)
        let transport = FakeTransport { request in
            request.url?.path == "/update/check"
                ? (202, Data()) : (409, Data("no check yet\n".utf8))
        }
        let client = DaemonClient(port: 1, tokenFile: home.data.tokenFile, transport: transport)

        #expect(try await client.checkForUpdate() == nil)
        #expect(try await client.announceUpdate("0.7.0") == "no check yet")

        #expect(transport.requests.map { $0.url?.path } == ["/update/check", "/update/announced"])
        let body = try #require(transport.requests.last?.httpBody)
        let sent = try JSONDecoder().decode(AnnounceRequest.self, from: body)
        #expect(sent.version == "0.7.0")
    }
}
