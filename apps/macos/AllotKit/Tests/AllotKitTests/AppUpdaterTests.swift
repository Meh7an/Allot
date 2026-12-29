import CryptoKit
import Foundation
import Testing

@testable import AllotKit

private let allotId = "tech.mehran.allot"

private func version(_ text: String) throws -> ServiceVersion {
    try #require(ServiceVersion(text))
}

/// An `Info.plist` in `app`, and nothing else a swap or a check needs.
private func writeApp(_ app: URL, id: String = allotId, version: String) throws {
    let contents = app.appendingPathComponent("Contents", isDirectory: true)
    try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
    let info: [String: String] = [
        "CFBundleExecutable": "Allot",
        "CFBundleIdentifier": id,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
    ]
    let data = try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
    try data.write(to: contents.appendingPathComponent("Info.plist"))
}

/// An app `codesign` can sign: the `Info.plist` and a real executable.
private func writeSignableApp(_ app: URL, version: String) throws {
    try writeApp(app, version: version)
    let macOS = app.appendingPathComponent("Contents/MacOS", isDirectory: true)
    try FileManager.default.createDirectory(at: macOS, withIntermediateDirectories: true)
    let executable = macOS.appendingPathComponent("Allot")
    try Data(contentsOf: URL(fileURLWithPath: "/usr/bin/true")).write(to: executable)
    try FileManager.default.setAttributes(
        [.posixPermissions: 0o755], ofItemAtPath: executable.path)
}

private func versionIn(_ app: URL) -> String? {
    let plist = app.appendingPathComponent("Contents/Info.plist")
    guard let data = try? Data(contentsOf: plist),
          let info = (try? PropertyListSerialization.propertyList(from: data, format: nil))
            as? [String: Any]
    else {
        return nil
    }
    return info["CFBundleShortVersionString"] as? String
}

private func sha256(_ data: Data) -> String {
    SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}

/// A release's zip and `.sha256` by name.
private func release(
    _ version: String,
    zip: Data = Data("zipped app".utf8),
    hash: String? = nil
) -> [String: Data] {
    let name = "allot-\(version)-macos-app.zip"
    return [name: zip, "\(name).sha256": Data("\(hash ?? sha256(zip))  \(name)\n".utf8)]
}

private final class FakeDownloader: UpdateDownloader, @unchecked Sendable {
    private let lock = NSLock()
    private let files: [String: Data]
    private var asked: [URL] = []

    init(_ files: [String: Data]) {
        self.files = files
    }

    var requests: [URL] {
        lock.withLock { asked }
    }

    func download(_ url: URL, to file: URL, limit: Int) async throws {
        lock.withLock { asked.append(url) }
        let name = url.lastPathComponent
        guard let data = files[name] else {
            throw AppUpdateError.status(file: name, code: 404)
        }
        try data.write(to: file)
    }
}

/// `ditto` unpacks an app of the given id and version, `codesign` and `osascript` answer as
/// told, and nothing is started.
private final class FakeTools: UpdateTools, @unchecked Sendable {
    private let lock = NSLock()
    private let unpacked: (id: String, version: String)
    private let signature: Int32
    private let signer: Int32
    private let administrator: ToolResult
    private var ran: [(program: String, arguments: [String])] = []
    private var spawns: [[String]] = []

    init(
        version: String = "0.7.0",
        id: String = allotId,
        signature: Int32 = 0,
        signer: Int32 = 0,
        administrator: ToolResult = ToolResult(status: 0)
    ) {
        unpacked = (id, version)
        self.signature = signature
        self.signer = signer
        self.administrator = administrator
    }

    func calls(of name: String) -> [[String]] {
        lock.withLock {
            ran.filter { $0.program.hasSuffix("/\(name)") }.map(\.arguments)
        }
    }

    var spawned: [[String]] {
        lock.withLock { spawns }
    }

    func run(_ program: String, _ arguments: [String]) async -> ToolResult {
        lock.withLock { ran.append((program: program, arguments: arguments)) }
        switch program {
        case "/usr/bin/ditto":
            // ditto -x -k <zip> <folder>
            let app = URL(fileURLWithPath: arguments[3]).appendingPathComponent("Allot.app")
            try? writeApp(app, id: unpacked.id, version: unpacked.version)
            return ToolResult(status: 0)
        case "/usr/bin/codesign" where arguments.contains { $0.hasPrefix("-R=") }:
            return ToolResult(status: signer)
        case "/usr/bin/codesign":
            return ToolResult(
                status: signature, output: signature == 0 ? "" : "invalid signature")
        case "/usr/bin/osascript":
            return administrator
        default:
            return ToolResult(status: 0)
        }
    }

    func spawn(_ program: String, _ arguments: [String]) throws {
        lock.withLock { spawns.append([program] + arguments) }
    }
}

/// The real tools, with no waiter started, so no test opens an app.
private struct RealToolsWithoutRelaunch: UpdateTools {
    func run(_ program: String, _ arguments: [String]) async -> ToolResult {
        await SystemTools().run(program, arguments)
    }

    func spawn(_ program: String, _ arguments: [String]) throws {}
}

private struct RefusingSwapper: BundleSwapper {
    let code: Int32

    func swap(_ staged: URL, _ installed: URL) -> Int32? {
        code
    }
}

/// Version 0.6.0 in a temporary `Applications`, and a caches folder beside it.
private struct Layout {
    let home: TemporaryHome

    init() throws {
        home = try TemporaryHome()
        try writeApp(app, version: "0.6.0")
    }

    var app: URL {
        home.url.appendingPathComponent("Applications/Allot.app", isDirectory: true)
    }

    var folder: URL {
        home.url.appendingPathComponent("caches/update", isDirectory: true)
    }

    var staged: URL {
        folder.appendingPathComponent("0.7.0/unpacked/Allot.app", isDirectory: true)
    }

    @MainActor
    func updater(
        _ downloader: any UpdateDownloader,
        tools: any UpdateTools = FakeTools(),
        swapper: any BundleSwapper = RenameSwapper(),
        environment: [String: String] = [:],
        team: String? = nil
    ) throws -> AppUpdater {
        let installed = InstalledApp(
            url: app, bundleId: allotId, version: try version("0.6.0"), team: team)
        return AppUpdater(
            app: installed, folder: folder, environment: environment, downloader: downloader,
            tools: tools, swapper: swapper, processId: 4242)
    }
}

@MainActor
@Suite struct AppUpdaterTests {
    @Test func aGoodUpdateSwapsTheNewAppInAndWaitsToOpenIt() async throws {
        let layout = try Layout()
        let downloader = FakeDownloader(release("0.7.0"))
        let tools = FakeTools()
        let updater = try layout.updater(downloader, tools: tools)
        var swapped = false
        updater.onSwapped = { swapped = true }

        await updater.update(to: try version("0.7.0"))

        #expect(swapped)
        #expect(versionIn(layout.app) == "0.7.0")
        #expect(!FileManager.default.fileExists(atPath: layout.staged.path))
        #expect(updater.run?.phase == .updating)
        let releases = "https://github.com/meh7an/allot/releases/download/v0.7.0/"
        #expect(downloader.requests.map(\.absoluteString) == [
            releases + "allot-0.7.0-macos-app.zip.sha256",
            releases + "allot-0.7.0-macos-app.zip",
        ])
        let codesign = try #require(tools.calls(of: "codesign").first)
        #expect(codesign.starts(with: ["--verify", "--strict", "--deep"]))
        #expect(tools.calls(of: "osascript").isEmpty)
        let waiter = try #require(tools.spawned.first)
        #expect(Array(waiter.suffix(2)) == ["4242", layout.app.path])
    }

    @Test func theSwapWaitsForWhatTheCallerStillRunsFromTheOldApp() async throws {
        let layout = try Layout()
        let updater = try layout.updater(FakeDownloader(release("0.7.0")))
        let app = layout.app
        var seen: String?
        updater.beforeSwap = { seen = versionIn(app) }

        await updater.update(to: try version("0.7.0"))

        #expect(seen == "0.6.0")
        #expect(versionIn(app) == "0.7.0")
    }

    @Test func aWrongHashChangesNothing() async throws {
        let layout = try Layout()
        let tools = FakeTools()
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0", hash: String(repeating: "0", count: 64))),
            tools: tools)

        await updater.update(to: try version("0.7.0"))

        #expect(updater.run?.phase
            == .failed("allot-0.7.0-macos-app.zip does not match its checksum"))
        #expect(versionIn(layout.app) == "0.6.0")
        #expect(tools.calls(of: "ditto").isEmpty)
        #expect(tools.spawned.isEmpty)
    }

    @Test func aDownloadThatIsNotThatReleaseIsRefused() async throws {
        let cases: [(FakeTools, AppUpdateError)] = [
            (FakeTools(id: "com.example.other"), .otherApp("com.example.other")),
            (FakeTools(version: "0.7.1"), .otherVersion("0.7.1")),
            (FakeTools(signature: 1), .signature("invalid signature")),
        ]
        for (tools, error) in cases {
            let layout = try Layout()
            let updater = try layout.updater(FakeDownloader(release("0.7.0")), tools: tools)

            await updater.update(to: try version("0.7.0"))

            #expect(updater.run?.phase == .failed(error.message))
            #expect(versionIn(layout.app) == "0.6.0")
            #expect(tools.spawned.isEmpty)
        }
    }

    @Test func anOlderOrEqualVersionIsNeverDownloaded() async throws {
        for older in ["0.6.0", "0.5.0"] {
            let layout = try Layout()
            let downloader = FakeDownloader(release(older))
            let updater = try layout.updater(downloader)

            await updater.update(to: try version(older))

            #expect(updater.run?.phase
                == .failed("\(older) is not newer than the Allot that runs"))
            #expect(downloader.requests.isEmpty)
        }
    }

    @Test func aReleaseWithoutTheAppSaysSo() async throws {
        let layout = try Layout()
        let updater = try layout.updater(FakeDownloader([:]))

        await updater.update(to: try version("0.7.0"))

        #expect(updater.run?.phase
            == .failed("the release has no allot-0.7.0-macos-app.zip.sha256"))
    }

    @Test func aFailedSwapLeavesTheOldAppWorkingAndHandsOver() async throws {
        let layout = try Layout()
        let tools = FakeTools()
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0")), tools: tools,
            swapper: RefusingSwapper(code: ENOSPC))

        await updater.update(to: try version("0.7.0"))

        let handOver = try #require(refusal(of: updater))
        #expect(handOver.reason.hasPrefix("replacing the app failed: "))
        #expect(!handOver.appManagement)
        #expect(handOver.app == layout.staged)
        #expect(versionIn(handOver.app) == "0.7.0")
        #expect(versionIn(layout.app) == "0.6.0")
        #expect(tools.calls(of: "osascript").isEmpty)
        #expect(tools.spawned.isEmpty)
    }

    @Test func aRefusedSwapIsTriedAgainAsAnAdministrator() async throws {
        let layout = try Layout()
        let zip = Data("zipped app".utf8)
        let tools = FakeTools()
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0", zip: zip)), tools: tools,
            swapper: RefusingSwapper(code: EACCES))
        var swapped = false
        updater.onSwapped = { swapped = true }

        await updater.update(to: try version("0.7.0"))

        #expect(swapped)
        let arguments = try #require(tools.calls(of: "osascript").first)
        #expect(Array(arguments.suffix(3)) == [
            layout.folder.appendingPathComponent("0.7.0/allot-0.7.0-macos-app.zip").path,
            sha256(zip),
            layout.app.path,
        ])
        #expect(tools.spawned.count == 1)
    }

    @Test func aRefusedAdministratorHandsOver() async throws {
        let layout = try Layout()
        let cancelled = ToolResult(
            status: 1, output: "0:55: execution error: User canceled. (-128)\n")
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0")), tools: FakeTools(administrator: cancelled),
            swapper: RefusingSwapper(code: EPERM))

        await updater.update(to: try version("0.7.0"))

        let handOver = try #require(refusal(of: updater))
        #expect(handOver.reason == "the administrator prompt was cancelled")
        #expect(handOver.appManagement)
        #expect(handOver.page.absoluteString
            == "https://github.com/meh7an/allot/releases/tag/v0.7.0")
        #expect(versionIn(layout.app) == "0.6.0")
    }

    @Test func removeInstalledKeepsOnlyNewerDownloads() throws {
        let layout = try Layout()
        for name in ["0.5.0", "0.6.0", "0.7.0", "notes"] {
            try FileManager.default.createDirectory(
                at: layout.folder.appendingPathComponent(name),
                withIntermediateDirectories: true)
        }

        try layout.updater(FakeDownloader([:])).removeInstalled()

        let left = try FileManager.default.contentsOfDirectory(atPath: layout.folder.path)
        #expect(left.sorted() == ["0.7.0", "notes"])
    }

    @Test func anUnusableBaseIsReportedBeforeAnythingIsAsked() async throws {
        let layout = try Layout()
        let downloader = FakeDownloader(release("0.7.0"))
        let updater = try layout.updater(
            downloader, environment: ["ALLOT_UPDATE_BASE": "http://example.com/releases"])

        await updater.update(to: try version("0.7.0"))

        #expect(updater.run?.phase
            == .failed(AppUpdateError.badBase("http://example.com/releases").message))
        #expect(downloader.requests.isEmpty)
    }

    // The real ditto, codesign, xattr and swap, with an app signed ad hoc here.
    @Test func theSystemToolsInstallASignedApp() async throws {
        let layout = try Layout()
        let zip = try await signedZip(layout, version: "0.7.0")
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0", zip: zip)), tools: RealToolsWithoutRelaunch())

        await updater.update(to: try version("0.7.0"))

        #expect(updater.run?.phase == .updating, "\(String(describing: updater.run))")
        #expect(versionIn(layout.app) == "0.7.0")
    }

    @Test func anAdHocAppDoesNotAskWhoSignedTheUpdate() async throws {
        let layout = try Layout()
        let tools = FakeTools(signer: 3)
        let updater = try layout.updater(FakeDownloader(release("0.7.0")), tools: tools)

        await updater.update(to: try version("0.7.0"))

        #expect(versionIn(layout.app) == "0.7.0")
        #expect(tools.calls(of: "codesign").count == 1)
    }

    @Test func aSignedAppTakesAnUpdateOfItsOwnTeam() async throws {
        let layout = try Layout()
        let tools = FakeTools()
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0")), tools: tools, team: "TEAM123456")

        await updater.update(to: try version("0.7.0"))

        #expect(versionIn(layout.app) == "0.7.0")
        let signer = try #require(tools.calls(of: "codesign").last)
        #expect(signer.contains { $0.contains("certificate leaf[subject.OU] = \"TEAM123456\"") })
        #expect(signer.last == layout.staged.path)
    }

    // The real codesign, which also has to accept the requirement's syntax.
    @Test func aSignedAppRefusesAnAdHocUpdate() async throws {
        let layout = try Layout()
        let zip = try await signedZip(layout, version: "0.7.0")
        let updater = try layout.updater(
            FakeDownloader(release("0.7.0", zip: zip)), tools: RealToolsWithoutRelaunch(),
            team: "TEAM123456")

        await updater.update(to: try version("0.7.0"))

        #expect(updater.run?.phase == .failed(AppUpdateError.otherSigner.message))
        #expect(versionIn(layout.app) == "0.6.0")
        let check = await SystemTools().run(
            "/usr/bin/codesign",
            ["--verify", "-R=" + DeveloperId.requirement(team: "TEAM123456"), layout.staged.path])
        #expect(check.output.contains("failed to satisfy"), "\(check.output)")
    }

    // What runs as root, run here as the user, who owns everything it touches.
    @Test func theAdministratorScriptInstallsOnlyTheDownloadItWasGiven() async throws {
        let layout = try Layout()
        let zip = try await signedZip(layout, version: "0.7.0")
        let file = layout.home.url.appendingPathComponent("download.zip")
        try zip.write(to: file)

        let wrong = await asRoot(file, String(repeating: "0", count: 64), layout.app)
        #expect(!wrong.succeeded)
        #expect(versionIn(layout.app) == "0.6.0")

        let right = await asRoot(file, sha256(zip), layout.app)
        #expect(right.succeeded, "\(right.output)")
        #expect(versionIn(layout.app) == "0.7.0")
    }

    @Test func theAdministratorAppleScriptCompiles() async throws {
        let home = try TemporaryHome()
        let compiled = home.url.appendingPathComponent("administrator.scpt")

        let result = await SystemTools().run(
            "/usr/bin/osacompile",
            ["-o", compiled.path] + AdminSwap.appleScript.flatMap { ["-e", $0] })

        #expect(result.succeeded, "\(result.output)")
    }

    private func asRoot(_ zip: URL, _ hash: String, _ installed: URL) async -> ToolResult {
        await SystemTools().run(
            "/bin/sh", ["-c", AdminSwap.script, "allot-update", zip.path, hash, installed.path])
    }

    private func refusal(of updater: AppUpdater) -> HandOver? {
        if case .handedOver(let handOver) = updater.run?.phase {
            return handOver
        }
        return nil
    }

    private func signedZip(_ layout: Layout, version: String) async throws -> Data {
        let app = layout.home.url.appendingPathComponent("built/Allot.app", isDirectory: true)
        try writeSignableApp(app, version: version)
        let tools = SystemTools()
        let signed = await tools.run("/usr/bin/codesign", ["--force", "--sign", "-", app.path])
        try #require(signed.succeeded, "\(signed.output)")
        let zip = layout.home.url.appendingPathComponent("built/app.zip")
        let zipped = await tools.run(
            "/usr/bin/ditto", ["-c", "-k", "--keepParent", app.path, zip.path])
        try #require(zipped.succeeded, "\(zipped.output)")
        return try Data(contentsOf: zip)
    }
}

@Suite struct UpdateSourceTests {
    @Test func takesHttpsAndLoopbackHttp() throws {
        for text in [
            "https://example.com/releases", "https://example.com/releases/",
            "http://127.0.0.1:8080/releases", "http://localhost:9", "http://[::1]:9/x",
        ] {
            let source = try UpdateSource(text)
            let url = source.pageURL(try version("0.7.0")).absoluteString
            #expect(url.hasSuffix("/tag/v0.7.0") && !url.contains("//tag"), "\(url)")
        }
    }

    @Test func refusesWhatCouldSendAnUpdateInTheClear() {
        for text in [
            "", "ftp://example.com/releases", "example.com/releases",
            "http://example.com/releases", "http://127.0.0.1.example.com/releases",
            "https://user:secret@example.com/releases", "https://example.com/releases?x=1",
            "https://example.com/releases#top", "https:///releases",
        ] {
            #expect(throws: AppUpdateError.badBase(text), "\(text)") {
                try UpdateSource(text)
            }
        }
    }

    @Test func fallsBackToGitHubWithoutTheVariable() throws {
        #expect(try UpdateSource.from([:]) == .github)
        #expect(try UpdateSource.from(["ALLOT_UPDATE_BASE": "  "]) == .github)
    }

    @Test func readsOneChecksumOfTheNamedFile() throws {
        let hash = String(repeating: "ab12", count: 16)
        let name = "allot-0.7.0-macos-app.zip"

        #expect(try AppRelease.listedHash("\(hash)  \(name)\n", for: name) == hash)
        #expect(try AppRelease.listedHash("\(hash.uppercased()) *\(name)", for: name) == hash)
        #expect(throws: AppUpdateError.checksumNamesOther(listed: "other", expected: name)) {
            try AppRelease.listedHash("\(hash)  other\n", for: name)
        }
        for text in ["", hash, "\(hash.dropLast())  \(name)", "\(hash)  \(name)  extra",
                     "\(hash)  \(name)\n\(hash)  \(name)\n"] {
            #expect(throws: AppUpdateError.badChecksumFile(name), "\(text)") {
                try AppRelease.listedHash(text, for: name)
            }
        }
    }
}
