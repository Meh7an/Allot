import Foundation

/// How a tool ended and what it said.
public struct ToolResult: Sendable, Equatable {
    /// The exit status, or `nil` when the tool could not run.
    public let status: Int32?

    /// What it printed, output and errors together.
    public let output: String

    public init(status: Int32?, output: String = "") {
        self.status = status
        self.output = output
    }

    public var succeeded: Bool {
        status == 0
    }

    /// The last line it said, or how it ended when it said nothing.
    public var lastLine: String {
        let line = output.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .last { !$0.isEmpty }
        if let line {
            return line
        }
        return status.map { "it exited with \($0)" } ?? "it could not run"
    }
}

/// Runs the system tools an update needs and starts its relaunch waiter; the tests pass a fake.
public protocol UpdateTools: Sendable {
    func run(_ program: String, _ arguments: [String]) async -> ToolResult

    /// Starts a program that keeps running after the app quits.
    ///
    /// - Throws: Why it could not start.
    func spawn(_ program: String, _ arguments: [String]) throws
}

/// Runs the tools with `Process`.
public struct SystemTools: UpdateTools {
    public init() {}

    // The pipe is read once the tool ends, which holds for the few lines these tools print.
    public func run(_ program: String, _ arguments: [String]) async -> ToolResult {
        await withCheckedContinuation { continuation in
            let process = Process()
            let pipe = Pipe()
            process.executableURL = URL(fileURLWithPath: program)
            process.arguments = arguments
            process.standardInput = FileHandle.nullDevice
            process.standardOutput = pipe
            process.standardError = pipe
            process.terminationHandler = { process in
                let pipe = process.standardOutput as? Pipe
                let data = pipe?.fileHandleForReading.readDataToEndOfFile() ?? Data()
                continuation.resume(returning: ToolResult(
                    status: process.terminationStatus,
                    output: String(decoding: data, as: UTF8.self)))
            }
            do {
                try process.run()
            } catch {
                continuation.resume(
                    returning: ToolResult(status: nil, output: error.localizedDescription))
            }
        }
    }

    public func spawn(_ program: String, _ arguments: [String]) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: program)
        process.arguments = arguments
        process.currentDirectoryURL = URL(fileURLWithPath: "/")
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        try process.run()
    }
}

/// Puts the new bundle in the old one's place; the tests pass a fake.
public protocol BundleSwapper: Sendable {
    /// Exchanges `staged` and `installed` in one step, so `installed` is never missing.
    ///
    /// - Returns: `nil` when they changed places, else the `errno`.
    func swap(_ staged: URL, _ installed: URL) -> Int32?
}

/// `renamex_np` with `RENAME_SWAP`, which needs both bundles on one disk, as the caches folder
/// and `/Applications` are.
public struct RenameSwapper: BundleSwapper {
    // RENAME_SWAP of <stdio.h>, spelled out because Swift may not import the macro.
    private static let renameSwap: UInt32 = 0x2

    public init() {}

    public func swap(_ staged: URL, _ installed: URL) -> Int32? {
        renamex_np(staged.path, installed.path, Self.renameSwap) == 0 ? nil : errno
    }
}
