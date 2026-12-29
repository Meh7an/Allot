import CryptoKit
import Foundation

/// The app bundle that is running.
public struct InstalledApp: Sendable, Equatable {
    public let url: URL
    public let bundleId: String
    public let version: ServiceVersion

    /// The team whose Developer ID signed the app, or `nil` for an ad hoc build. Updates of a
    /// signed app must come from the same team.
    public let team: String?

    public init(url: URL, bundleId: String, version: ServiceVersion, team: String? = nil) {
        self.url = url
        self.bundleId = bundleId
        self.version = version
        self.team = team
    }

    /// - Returns: `nil` for what is not an app bundle with an id and a version, as a test run.
    public init?(bundle: Bundle) {
        let text = bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        guard bundle.bundleURL.pathExtension == "app",
              let bundleId = bundle.bundleIdentifier,
              let version = text.flatMap(ServiceVersion.init)
        else {
            return nil
        }
        self.init(
            url: bundle.bundleURL, bundleId: bundleId, version: version,
            team: DeveloperId.runningTeam())
    }
}

/// What the user needs to finish an update the app could not.
public struct HandOver: Sendable, Equatable {
    public let reason: String

    /// The verified new app, for Show in Finder.
    public let app: URL

    /// The release's page.
    public let page: URL

    /// The refusal was `EPERM`, which Privacy & Security › App Management may lift.
    public let appManagement: Bool

    public init(reason: String, app: URL, page: URL, appManagement: Bool) {
        self.reason = reason
        self.app = app
        self.page = page
        self.appManagement = appManagement
    }
}

/// A newer release the app is installing, or how that ended.
public struct AppUpdateRun: Sendable, Equatable {
    public enum Phase: Sendable, Equatable {
        /// Downloading, verifying, swapping, or waiting for the app to quit and open again.
        case updating
        case failed(String)
        case handedOver(HandOver)
    }

    public let version: ServiceVersion
    public let phase: Phase

    public init(version: ServiceVersion, phase: Phase) {
        self.version = version
        self.phase = phase
    }
}

/// Why an update stopped before the swap, in words that end a sentence about the update.
public enum AppUpdateError: Error, Sendable, Equatable {
    case notNewer(ServiceVersion)
    case badBase(String)
    case network(file: String, reason: String)
    case status(file: String, code: Int)
    case tooLarge(String)
    case badChecksumFile(String)
    case checksumNamesOther(listed: String, expected: String)
    case checksumMismatch(String)
    case unpack(String)
    case noApp
    case signature(String)
    case otherSigner
    case otherApp(String)
    case otherVersion(String)

    public var message: String {
        switch self {
        case .notNewer(let version):
            "\(version) is not newer than the Allot that runs"
        case .badBase(let base):
            "ALLOT_UPDATE_BASE is not an address releases are read from: \(base)"
        case .network(let file, let reason):
            "downloading \(file) failed: \(reason)"
        case .status(let file, 404):
            "the release has no \(file)"
        case .status(let file, let code):
            "downloading \(file) failed: the server answered \(code)"
        case .tooLarge(let file):
            "\(file) is larger than expected"
        case .badChecksumFile(let file):
            "\(AppRelease.checksumName(file)) is not a checksum of one file"
        case .checksumNamesOther(let listed, let expected):
            "\(AppRelease.checksumName(expected)) lists \(listed) instead"
        case .checksumMismatch(let file):
            "\(file) does not match its checksum"
        case .unpack(let reason):
            "unpacking the download failed: \(reason)"
        case .noApp:
            "the download has no readable Allot.app"
        case .signature(let reason):
            "the downloaded app's signature is broken: \(reason)"
        case .otherSigner:
            "the downloaded app is not signed by the developer who signed this one"
        case .otherApp(let bundleId):
            "the download is not Allot but \(bundleId)"
        case .otherVersion(let version):
            "the download is Allot \(version), not the release asked for"
        }
    }
}

/// Updates the running app to a newer release: downloads its zip and checksum, verifies what it
/// unpacks, swaps it for the running bundle and leaves a waiter that opens it once this app has
/// quit. The new app then installs the service it carries. A swap macOS refuses is tried once
/// more as an administrator, then handed to the user while the old app keeps running. One
/// update at a time.
@MainActor
public final class AppUpdater {
    public nonisolated static let folderName = "update"

    private nonisolated static let appName = "Allot.app"
    private nonisolated static let checksumLimit = 4 * 1024
    private nonisolated static let zipLimit = 256 * 1024 * 1024

    // Waits for the app with the pid $1 to quit, then opens $2. `open -n`, since LaunchServices
    // refuses a plain open of a path for some seconds after its app quit.
    private nonisolated static let waiter = """
        while /bin/kill -0 "$1" 2>/dev/null; do /bin/sleep 0.1; done
        for attempt in 1 2 3 4 5; do
            /usr/bin/open -n "$2" && exit 0
            /bin/sleep 1
        done
        exit 1
        """

    public let app: InstalledApp

    /// The update under way or the one that did not finish, else `nil`.
    public private(set) var run: AppUpdateRun? {
        didSet {
            onChange?(run)
        }
    }

    public var onChange: ((AppUpdateRun?) -> Void)?

    /// Awaited once the new app is verified, just before the swap, so the caller can finish
    /// what still runs from this bundle.
    public var beforeSwap: (@MainActor () async -> Void)?

    /// The new app is in place, and its waiter opens it once this one has quit.
    public var onSwapped: (() -> Void)?

    private let folder: URL
    private let environment: [String: String]
    private let downloader: any UpdateDownloader
    private let tools: any UpdateTools
    private let swapper: any BundleSwapper
    private let processId: Int32

    /// - Parameters:
    ///   - app: The running app.
    ///   - folder: Where downloads are unpacked, on the app's disk (``defaultFolder(bundleId:)``).
    ///   - environment: Holds `ALLOT_UPDATE_BASE`, if anything does.
    ///   - downloader: Fetches the release's files.
    ///   - tools: Runs `ditto`, `codesign`, `xattr`, `osascript` and the waiter.
    ///   - swapper: Exchanges the two bundles.
    ///   - processId: The process the waiter waits for.
    public init(
        app: InstalledApp,
        folder: URL,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        downloader: any UpdateDownloader = URLSessionDownloader(),
        tools: any UpdateTools = SystemTools(),
        swapper: any BundleSwapper = RenameSwapper(),
        processId: Int32 = ProcessInfo.processInfo.processIdentifier
    ) {
        self.app = app
        self.folder = folder
        self.environment = environment
        self.downloader = downloader
        self.tools = tools
        self.swapper = swapper
        self.processId = processId
    }

    /// `~/Library/Caches/<bundle id>/update`.
    public nonisolated static func defaultFolder(bundleId: String) -> URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(bundleId, isDirectory: true)
            .appendingPathComponent(folderName, isDirectory: true)
    }

    /// Removes the downloads of releases this app already is, or has passed.
    public func removeInstalled() {
        // A new app opened from its download, as after a hand-over, keeps the files it runs.
        guard !app.url.path.hasPrefix(folder.path) else {
            return
        }
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        for name in names {
            if let version = ServiceVersion(name), version <= app.version {
                try? FileManager.default.removeItem(at: folder.appendingPathComponent(name))
            }
        }
    }

    /// Installs `version`, which must be newer than the running app. ``run`` says how far it is,
    /// and ``onSwapped`` is called once the new app is in place. A call while an update is under
    /// way does nothing.
    public func update(to version: ServiceVersion) async {
        guard run?.phase != .updating else {
            return
        }
        run = AppUpdateRun(version: version, phase: .updating)
        let phase: AppUpdateRun.Phase
        do {
            let staged = try await stage(version)
            await beforeSwap?()
            if let handOver = await swapIn(staged) {
                phase = .handedOver(handOver)
            } else if let problem = relaunch() {
                phase = .failed(problem)
            } else {
                onSwapped?()
                return
            }
        } catch let error as AppUpdateError {
            phase = .failed(error.message)
        } catch {
            phase = .failed(error.localizedDescription)
        }
        run = AppUpdateRun(version: version, phase: phase)
    }

    private struct Staged {
        let app: URL
        let zip: URL
        let hash: String
        let page: URL
    }

    // Downloads and verifies the release into a folder of its own; nothing outside it changes.
    private func stage(_ version: ServiceVersion) async throws -> Staged {
        guard version > app.version else {
            throw AppUpdateError.notNewer(version)
        }
        let source = try UpdateSource.from(environment)
        let work = folder.appendingPathComponent(version.description, isDirectory: true)
        try? FileManager.default.removeItem(at: work)
        try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)

        let name = AppRelease.appZip(version)
        let checksumName = AppRelease.checksumName(name)
        let checksum = work.appendingPathComponent(checksumName)
        try await downloader.download(
            source.fileURL(version, checksumName), to: checksum, limit: Self.checksumLimit)
        let listed = String(decoding: try Data(contentsOf: checksum), as: UTF8.self)
        let hash = try AppRelease.listedHash(listed, for: name)

        let zip = work.appendingPathComponent(name)
        try await downloader.download(
            source.fileURL(version, name), to: zip, limit: Self.zipLimit)
        guard try await Self.sha256(of: zip) == hash else {
            try? FileManager.default.removeItem(at: zip)
            throw AppUpdateError.checksumMismatch(name)
        }

        let unpacked = work.appendingPathComponent("unpacked", isDirectory: true)
        let ditto = await tools.run("/usr/bin/ditto", ["-x", "-k", zip.path, unpacked.path])
        guard ditto.succeeded else {
            throw AppUpdateError.unpack(ditto.lastLine)
        }
        let new = unpacked.appendingPathComponent(Self.appName, isDirectory: true)
        try await verify(new, version)
        return Staged(app: new, zip: zip, hash: hash, page: source.pageURL(version))
    }

    private func verify(_ new: URL, _ version: ServiceVersion) async throws {
        guard FileManager.default.fileExists(atPath: new.path) else {
            throw AppUpdateError.noApp
        }
        let signature = await tools.run(
            "/usr/bin/codesign", ["--verify", "--strict", "--deep", new.path])
        guard signature.succeeded else {
            throw AppUpdateError.signature(signature.lastLine)
        }
        if let team = app.team {
            let signer = await tools.run(
                "/usr/bin/codesign",
                ["--verify", "-R=" + DeveloperId.requirement(team: team), new.path])
            guard signer.succeeded else {
                throw AppUpdateError.otherSigner
            }
        }
        let plist = new.appendingPathComponent("Contents/Info.plist")
        guard let data = try? Data(contentsOf: plist),
              let info = (try? PropertyListSerialization.propertyList(from: data, format: nil))
                as? [String: Any]
        else {
            throw AppUpdateError.noApp
        }
        let bundleId = info["CFBundleIdentifier"] as? String ?? ""
        guard bundleId == app.bundleId else {
            throw AppUpdateError.otherApp(bundleId)
        }
        let found = info["CFBundleShortVersionString"] as? String ?? ""
        guard ServiceVersion(found) == version else {
            throw AppUpdateError.otherVersion(found)
        }
        // The download carries no quarantine; this clears one all the same.
        _ = await tools.run("/usr/bin/xattr", ["-dr", "com.apple.quarantine", new.path])
    }

    // Puts the new bundle in place, asking for an administrator when macOS refuses; the old one
    // keeps running either way. After a swap it sits where the new one was unpacked.
    private func swapIn(_ staged: Staged) async -> HandOver? {
        guard let refused = swapper.swap(staged.app, app.url) else {
            try? FileManager.default.removeItem(at: staged.app)
            return nil
        }
        let handOver = { (reason: String) in
            HandOver(
                reason: reason, app: staged.app, page: staged.page,
                appManagement: refused == EPERM)
        }
        guard refused == EPERM || refused == EACCES else {
            return handOver(Self.refusal(refused))
        }
        let administrator = await tools.run(
            AdminSwap.program,
            AdminSwap.arguments(zip: staged.zip, hash: staged.hash, installed: app.url))
        return administrator.succeeded ? nil : handOver(AdminSwap.reason(administrator))
    }

    private func relaunch() -> String? {
        do {
            try tools.spawn(
                "/bin/sh",
                ["-c", Self.waiter, "allot-relaunch", String(processId), app.url.path])
            return nil
        } catch {
            return "the new app is in place; quit Allot and open it again"
        }
    }

    // Why a swap that no administrator would change failed.
    private nonisolated static func refusal(_ code: Int32) -> String {
        switch code {
        case EROFS:
            "Allot runs from a disk that cannot be written, such as the disk image it came on"
        case EXDEV:
            "Allot is on another disk than your caches"
        default:
            "replacing the app failed: \(String(cString: strerror(code)))"
        }
    }

    private nonisolated static func sha256(of file: URL) async throws -> String {
        let handle = try FileHandle(forReadingFrom: file)
        defer {
            try? handle.close()
        }
        var hasher = SHA256()
        while let chunk = try handle.read(upToCount: 1 << 20), !chunk.isEmpty {
            hasher.update(data: chunk)
        }
        return hasher.finalize().map { String(format: "%02x", $0) }.joined()
    }
}
