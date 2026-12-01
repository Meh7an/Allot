import Foundation

/// Saves what a release serves to disk; the tests pass a fake.
public protocol UpdateDownloader: Sendable {
    /// Saves what `url` serves as `file`, which must not be there yet.
    ///
    /// - Throws: ``AppUpdateError`` when it is not served, or is larger than `limit` bytes.
    func download(_ url: URL, to file: URL, limit: Int) async throws
}

/// Downloads with URLSession. The app does not set `LSFileQuarantineEnabled`, so what it saves
/// carries no quarantine and Gatekeeper is not asked about the new app again.
public struct URLSessionDownloader: UpdateDownloader {
    private let session: URLSession

    public init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.waitsForConnectivity = false
        configuration.urlCache = nil
        // How long without new bytes counts as stalled, and how long one file may take.
        configuration.timeoutIntervalForRequest = 30
        configuration.timeoutIntervalForResource = 15 * 60
        session = URLSession(configuration: configuration)
    }

    public func download(_ url: URL, to file: URL, limit: Int) async throws {
        let name = url.lastPathComponent
        let temporary: URL
        let response: URLResponse
        do {
            (temporary, response) = try await session.download(from: url)
        } catch {
            throw AppUpdateError.network(file: name, reason: error.localizedDescription)
        }
        defer {
            try? FileManager.default.removeItem(at: temporary)
        }
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard status == 200 else {
            throw AppUpdateError.status(file: name, code: status)
        }
        let size = try temporary.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        guard size <= limit else {
            throw AppUpdateError.tooLarge(name)
        }
        try FileManager.default.moveItem(at: temporary, to: file)
    }
}
