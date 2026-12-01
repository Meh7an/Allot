import Foundation

/// The URL with which `allot update` hands its update to the app,
/// `tech.mehran.allot://update?version=X.Y.Z`.
public struct UpdateLink: Sendable, Equatable {
    public static let scheme = "tech.mehran.allot"

    // A run that says it installs for longer than this is dead, as allotd takes it.
    private static let staleMs: Int64 = 2 * 60 * 60 * 1000

    public let version: ServiceVersion

    public init?(_ url: URL) {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme == Self.scheme, parts.host == "update",
              let text = parts.queryItems?.first(where: { $0.name == "version" })?.value,
              let version = ServiceVersion(text)
        else {
            return nil
        }
        self.version = version
    }

    /// Whether a running `allot update` is installing this release, as it records in
    /// `~/.allot/update-install.json`. Any app or web page can open the URL, so only then does
    /// the app update without a click.
    ///
    /// - Parameters:
    ///   - record: The run's record.
    ///   - nowMs: Now, in milliseconds since the Unix epoch.
    public func isFromRunningUpdate(_ record: URL, nowMs: Int64) -> Bool {
        isFromRunningUpdate(record, nowMs: nowMs, isRunning: Self.processRuns)
    }

    func isFromRunningUpdate(
        _ record: URL,
        nowMs: Int64,
        isRunning: (Int32) -> Bool
    ) -> Bool {
        guard let data = try? Data(contentsOf: record),
              let run = try? JSONDecoder().decode(Record.self, from: data)
        else {
            return false
        }
        return run.state == "installing"
            && ServiceVersion(run.version) == version
            && nowMs - run.startedAtMs <= Self.staleMs
            && isRunning(run.pid)
    }

    private static func processRuns(_ pid: Int32) -> Bool {
        // Signal 0 only asks; a pid below 1 would ask about a whole process group.
        pid > 0 && (kill(pid, 0) == 0 || errno == EPERM)
    }

    // The members of the record the rule needs; the others are ignored.
    private struct Record: Decodable {
        let state: String
        let version: String
        let pid: Int32
        let startedAtMs: Int64

        enum CodingKeys: String, CodingKey {
            case state
            case version
            case pid
            case startedAtMs = "started_at_ms"
        }
    }
}
