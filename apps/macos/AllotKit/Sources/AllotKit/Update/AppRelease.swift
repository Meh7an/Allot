import Foundation
import Network

/// The files of a release the app downloads, with the names `allot_shared::release` gives; a
/// test there holds these spellings to its own.
public enum AppRelease {
    /// `Allot.app`, zipped.
    public static func appZip(_ version: ServiceVersion) -> String {
        "allot-\(version)-macos-app.zip"
    }

    /// The checksum file beside `file`.
    public static func checksumName(_ file: String) -> String {
        "\(file).sha256"
    }

    public static func tag(_ version: ServiceVersion) -> String {
        "v\(version)"
    }

    /// The hash a `.sha256` file lists for `name`, in lower case, read as `allot update` reads
    /// it: one line, `<hash>  <name>`, where a `*` may come before the name.
    ///
    /// - Throws: ``AppUpdateError`` when the text is not one checksum of `name`.
    static func listedHash(_ text: String, for name: String) throws -> String {
        let lines = text.split(whereSeparator: \.isNewline)
            .filter { !$0.allSatisfy(\.isWhitespace) }
        guard lines.count == 1 else {
            throw AppUpdateError.badChecksumFile(name)
        }
        let fields = lines[0].split(whereSeparator: \.isWhitespace)
        guard fields.count == 2, fields[0].count == 64,
              fields[0].allSatisfy({ $0.isASCII && $0.isHexDigit })
        else {
            throw AppUpdateError.badChecksumFile(name)
        }
        let listed = fields[1].hasPrefix("*") ? fields[1].dropFirst() : fields[1]
        guard String(listed) == name else {
            throw AppUpdateError.checksumNamesOther(listed: String(listed), expected: name)
        }
        return fields[0].lowercased()
    }
}

/// Where releases come from: GitHub, or the `ALLOT_UPDATE_BASE` that `allot update` reads too.
public struct UpdateSource: Sendable, Equatable {
    public static let baseVariable = "ALLOT_UPDATE_BASE"

    // A literal address always parses.
    public static let github = UpdateSource(
        checked: URL(string: "https://github.com/meh7an/allot/releases")!)

    /// `<base>/download/<tag>/<file>` serves a release's files, `<base>/tag/<tag>` is its page.
    public let base: URL

    private init(checked: URL) {
        base = checked
    }

    /// An `https` address, or an `http` one of a loopback host, so a stray variable cannot send
    /// an update over a network in the clear. Credentials, a query and a fragment are refused.
    ///
    /// - Throws: ``AppUpdateError/badBase(_:)``.
    public init(_ text: String) throws {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = URLComponents(string: trimmed), let url = parts.url,
              let host = parts.host, !host.isEmpty,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.scheme == "https" || parts.scheme == "http" && Self.isLoopback(host)
        else {
            throw AppUpdateError.badBase(text)
        }
        base = url
    }

    /// The source ``baseVariable`` names, or GitHub's while it is unset or empty.
    ///
    /// - Throws: ``AppUpdateError/badBase(_:)``.
    public static func from(_ environment: [String: String]) throws -> UpdateSource {
        let text = environment[baseVariable]?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let text, !text.isEmpty else {
            return github
        }
        return try UpdateSource(text)
    }

    public func fileURL(_ version: ServiceVersion, _ file: String) -> URL {
        base.appendingPathComponent("download")
            .appendingPathComponent(AppRelease.tag(version))
            .appendingPathComponent(file)
    }

    public func pageURL(_ version: ServiceVersion) -> URL {
        base.appendingPathComponent("tag").appendingPathComponent(AppRelease.tag(version))
    }

    private static func isLoopback(_ host: String) -> Bool {
        let bare = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        return bare.caseInsensitiveCompare("localhost") == .orderedSame
            || IPv4Address(bare)?.isLoopback == true
            || IPv6Address(bare)?.isLoopback == true
    }
}
