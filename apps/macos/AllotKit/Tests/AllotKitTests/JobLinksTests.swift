import AllotContract
import Foundation
import Testing

@testable import AllotKit

// The cases are contract/text-fixtures/job-links.json, which the GNOME, KDE and Windows tests
// run too. A window case applies here when its expect has a "macos" key: the PID of the app to
// bring forward, or null. The folder-name and title cases have no macOS counterpart.
@Suite struct JobLinksTests {
    private typealias Object = [String: Any]

    private static func entries(_ name: String) throws -> [Object] {
        let data = try Fixtures.textData("job-links.json")
        let cases = try #require(try JSONSerialization.jsonObject(with: data) as? Object)
        return try #require(cases[name] as? [Object])
    }

    private static func chain(_ entry: Object) throws -> [HostProcess] {
        let chain = try #require(entry["chain"] as? [Object])
        return try JSONDecoder().decode(
            [HostProcess].self, from: JSONSerialization.data(withJSONObject: chain))
    }

    private static func row(_ name: String) throws -> LinkRow {
        switch name {
        case "active": .active
        case "queued": .queued
        case "recent": .recent
        default: throw CocoaError(.coderReadCorrupt)
        }
    }

    @Test func theNearestRegularAppWithABundleIsPicked() throws {
        var ran = 0
        for entry in try Self.entries("windows") {
            let expect = try #require(entry["expect"] as? Object)
            guard let expected = expect["macos"] else {
                continue
            }
            var apps: [HostAppCandidate] = []
            for app in try #require(entry["apps"] as? [Object]) {
                apps.append(
                    HostAppCandidate(
                        pid: try #require((app["pid"] as? NSNumber)?.uint32Value),
                        regular: try #require(app["regular"] as? Bool),
                        bundle: try #require(app["bundle"] as? Bool)))
            }
            let pick = HostApp.pick(chain: try Self.chain(entry), apps: apps)
            #expect(
                pick == (expected as? NSNumber)?.uint32Value,
                "\(entry["name"] as? String ?? "")")
            ran += 1
        }
        #expect(ran > 0)
    }

    @Test func onlyAnActiveJobWithALiveChainHasACommandLink() throws {
        for entry in try Self.entries("links") {
            let expect = try #require(entry["expect"] as? Object)
            let links = JobLinks.of(
                try Self.row(try #require(entry["row"] as? String)),
                hostChain: try Self.chain(entry),
                cwdOpenable: try #require(entry["cwd_openable"] as? Bool),
                appGone: try #require(entry["app_gone"] as? Bool))
            let expected = JobLinks(
                command: try #require(expect["command"] as? Bool),
                folder: try #require(expect["folder"] as? Bool))
            #expect(links == expected, "\(entry["name"] as? String ?? "")")
        }
    }
}
