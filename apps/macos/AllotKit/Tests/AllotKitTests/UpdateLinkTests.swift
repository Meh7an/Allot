import Foundation
import Testing

@testable import AllotKit

@Suite struct UpdateLinkTests {
    private let nowMs: Int64 = 1_792_824_720_000

    private func link(_ text: String) -> UpdateLink? {
        URL(string: text).flatMap { UpdateLink($0) }
    }

    @Test func readsTheHandOffURL() {
        let read = link("tech.mehran.allot://update?version=0.7.0")

        #expect(read?.version == ServiceVersion("0.7.0"))
    }

    @Test func refusesOtherURLs() {
        for text in [
            "https://update?version=0.7.0", "tech.mehran.allot://other?version=0.7.0",
            "tech.mehran.allot://update", "tech.mehran.allot://update?version=latest",
            "tech.mehran.allot://update?version=../0.7.0",
        ] {
            #expect(link(text) == nil, "\(text)")
        }
    }

    @Test func onlyARunningUpdateOfThatReleaseIsTrusted() throws {
        let home = try TemporaryHome()
        let record = home.data.updateOutcomeFile
        let update = try #require(link("tech.mehran.allot://update?version=0.7.0"))
        func trusted(
            _ state: String,
            _ version: String,
            ageMs: Int64 = 1000,
            alive: Bool = true
        ) throws -> Bool {
            try home.write(
                """
                {"state": "\(state)", "version": "\(version)", "pid": 99,
                 "started_at_ms": \(nowMs - ageMs), "finished_at_ms": null,
                 "reason": null, "notes": []}
                """,
                to: record)
            return update.isFromRunningUpdate(record, nowMs: nowMs) { alive && $0 == 99 }
        }

        #expect(try trusted("installing", "0.7.0"))
        #expect(try !trusted("succeeded", "0.7.0"))
        #expect(try !trusted("failed", "0.7.0"))
        #expect(try !trusted("installing", "0.7.1"))
        #expect(try !trusted("installing", "0.7.0", ageMs: 3 * 60 * 60 * 1000))
        #expect(try !trusted("installing", "0.7.0", alive: false))
    }

    @Test func aMissingOrGarbledRecordIsNotTrusted() throws {
        let home = try TemporaryHome()
        let update = try #require(link("tech.mehran.allot://update?version=0.7.0"))

        #expect(!update.isFromRunningUpdate(home.data.updateOutcomeFile, nowMs: nowMs))
        try home.write("not json", to: home.data.updateOutcomeFile)
        #expect(!update.isFromRunningUpdate(home.data.updateOutcomeFile, nowMs: nowMs))
    }
}
