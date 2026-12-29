import AllotContract
import Foundation
import Testing

@testable import AllotKit

/// `contract/fixtures`, six levels above this file.
private let fixtureDirectory = URL(filePath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .appending(path: "contract/fixtures")

/// `contract/text-fixtures`, the value-to-text cases every port runs; they are not contract
/// payloads, so they live beside `contract/fixtures`.
private let textFixtureDirectory = fixtureDirectory
    .deletingLastPathComponent()
    .appending(path: "text-fixtures")

enum Fixtures {
    static func data(_ name: String) throws -> Data {
        try Data(contentsOf: fixtureDirectory.appending(path: name))
    }

    static func textData(_ name: String) throws -> Data {
        try Data(contentsOf: textFixtureDirectory.appending(path: name))
    }

    static func state(_ name: String) throws -> UiState {
        try JSONDecoder().decode(UiState.self, from: data("ui-state-\(name).json"))
    }
}

/// Builds UI states from a few jobs, since the generated types have no public memberwise
/// initializers: the JSON is the first-run fixture with sessions, active and queue replaced.
enum States {
    typealias Object = [String: Any]

    static func state(
        sessions: [Object] = [],
        active: [Object] = [],
        queue: [Object] = []
    ) throws -> UiState {
        let base = try Fixtures.data("ui-state-first-run.json")
        guard var object = try JSONSerialization.jsonObject(with: base) as? Object else {
            throw CocoaError(.coderReadCorrupt)
        }
        object["sessions"] = sessions
        object["active"] = active
        object["queue"] = queue
        let data = try JSONSerialization.data(withJSONObject: object)
        return try JSONDecoder().decode(UiState.self, from: data)
    }

    static func session(
        _ id: String,
        cwd: String? = "/Users/user/work/app",
        cores: Double = 1.5,
        ramMb: Int = 2048
    ) -> Object {
        [
            "session": id,
            "cwd": cwd.map { $0 as Any } ?? NSNull(),
            "usage": ["cores": cores, "ram_mb": ramMb, "gpu_pct": 0.0, "vram_mb": 0],
        ]
    }

    static func active(
        _ id: Int64,
        session: String,
        label: String = "cargo build",
        benchmark: Bool = false,
        cwd: String = "/Users/user/work/app"
    ) -> Object {
        [
            "lease": lease(id, session, label, benchmark, cwd, state: "active"),
            "process": NSNull(),
            "quiet_at_start": NSNull(),
        ]
    }

    /// - Parameter phase: The benchmark verdict's phase: `draining`, `measuring` or `noisy`.
    static func queued(
        _ id: Int64,
        session: String,
        label: String = "cargo test",
        benchmark: Bool = false,
        phase: String? = nil,
        cwd: String = "/Users/user/work/app"
    ) -> Object {
        var verdict: Object = ["fits": false, "reasons": [], "wait_estimate_secs": NSNull()]
        switch phase {
        case "draining":
            verdict["benchmark"] = ["phase": "draining", "active_leases": 1]
        case "measuring":
            verdict["benchmark"] = [
                "phase": "measuring", "measured_secs": 4, "needed_secs": 10,
                "cpu_avg_pct": 3.0, "gpu_avg_pct": 0.0,
            ]
        case "noisy":
            verdict["benchmark"] = [
                "phase": "noisy", "cpu_avg_pct": 30.0, "cpu_limit_pct": 10.0,
                "gpu_avg_pct": 0.0, "gpu_limit_pct": 10.0, "grant_anyway_in_secs": 50,
            ]
        default:
            break
        }
        return [
            "lease": lease(id, session, label, benchmark, cwd, state: "queued"),
            "position": 1,
            "verdict": verdict,
        ]
    }

    private static func lease(
        _ id: Int64,
        _ session: String,
        _ label: String,
        _ benchmark: Bool,
        _ cwd: String,
        state: String
    ) -> Object {
        [
            "id": id,
            "holder": ["session": session, "pid": 100, "pid_start_time": 1],
            "kind": benchmark ? "benchmark_exclusive" : "normal",
            "state": state,
            "class": "cpu_heavy",
            "profile": [
                "cores": 4.0, "ram_mb": 2048, "gpu_pct": 0.0, "vram_mb": 0, "est_secs": 60,
            ],
            "label": label,
            "cwd": cwd,
            "requested_at_ms": 1_792_824_700_000,
            "granted_at_ms": state == "active" ? 1_792_824_710_000 as Any : NSNull(),
            "ended_at_ms": NSNull(),
            "expires_at_ms": 1_792_824_765_000,
        ]
    }
}

/// Answers each request from a handler and records what was sent.
final class FakeTransport: HTTPTransport, @unchecked Sendable {
    typealias Handler = @Sendable (URLRequest) throws -> (Int, Data)

    private let lock = NSLock()
    private let handler: Handler
    private var sent: [URLRequest] = []

    init(_ handler: @escaping Handler) {
        self.handler = handler
    }

    var requests: [URLRequest] {
        lock.withLock { sent }
    }

    func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
        lock.withLock { sent.append(request) }
        let (status, body) = try handler(request)
        // The request URL is always an absolute http URL here.
        let response = HTTPURLResponse(
            url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!
        return (body, response)
    }
}

/// A temporary home with `.allot` inside, removed when the test drops it.
final class TemporaryHome {
    let url: URL

    init() throws {
        url = FileManager.default.temporaryDirectory
            .appending(path: "allotkit-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    }

    var data: DataDirectory {
        DataDirectory.under(home: url)
    }

    func write(_ text: String, to file: URL) throws {
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: file)
    }

    deinit {
        try? FileManager.default.removeItem(at: url)
    }
}

/// A local clock the tests move by hand.
final class TestClock {
    private(set) var now = ContinuousClock.now

    func advance(_ duration: Duration) {
        now += duration
    }

    var source: () -> ContinuousClock.Instant {
        { self.now }
    }
}

@MainActor
func waitUntil(within limit: Duration = .seconds(2), _ condition: () -> Bool) async throws {
    let deadline = ContinuousClock.now + limit
    while !condition() {
        try #require(ContinuousClock.now < deadline, "timed out")
        try await Task.sleep(for: .milliseconds(10))
    }
}

/// Changes a decoded state through its JSON, since the generated types are immutable.
enum Edit {
    typealias Object = States.Object

    static func state(
        _ state: UiState,
        _ change: (inout Object) throws -> Void
    ) throws -> UiState {
        guard var object = try JSONSerialization.jsonObject(
            with: JSONEncoder().encode(state)) as? Object
        else {
            throw CocoaError(.coderReadCorrupt)
        }
        try change(&object)
        let data = try JSONSerialization.data(withJSONObject: object)
        return try JSONDecoder().decode(UiState.self, from: data)
    }

    /// The job at `index` of `list` (`active` or `queue`).
    static func job(
        _ object: inout Object,
        _ list: String,
        _ index: Int,
        _ change: (inout Object) -> Void
    ) {
        var jobs = object[list] as? [Object] ?? []
        change(&jobs[index])
        object[list] = jobs
    }

    static func lease(
        _ object: inout Object,
        _ list: String,
        _ index: Int,
        _ change: (inout Object) -> Void
    ) {
        job(&object, list, index) { job in
            var lease = job["lease"] as? Object ?? [:]
            change(&lease)
            job["lease"] = lease
        }
    }

    static func verdict(_ object: inout Object, _ index: Int, _ change: (inout Object) -> Void) {
        job(&object, "queue", index) { job in
            var verdict = job["verdict"] as? Object ?? [:]
            change(&verdict)
            job["verdict"] = verdict
        }
    }

    static func estimate(_ object: inout Object, _ list: String, _ index: Int, secs: Int) {
        lease(&object, list, index) { lease in
            var profile = lease["profile"] as? Object ?? [:]
            profile["est_secs"] = secs
            lease["profile"] = profile
        }
    }

    /// Adds an entry to allotd's ended list.
    static func ended(_ object: inout Object, lease: Int64, cause: String, reason: String = "") {
        var ended = object["ended"] as? [Object] ?? []
        ended.append([
            "cause": cause, "command": "cargo build --release",
            "ended_at_ms": Handoff.nowMs, "granted_at_ms": Handoff.nowMs - 186_000,
            "lease_id": lease, "reason": reason, "session": Handoff.sessionOf("cargo"),
        ])
        object["ended"] = ended
    }
}

/// Answers every Kill and Remove with one result and records the leases.
actor FakeStopper: JobStopper {
    private let result: StopResult
    private(set) var killed: [Int64] = []
    private(set) var removed: [Int64] = []

    init(_ result: StopResult) {
        self.result = result
    }

    func kill(_ lease: Int64) async throws -> StopResult {
        killed.append(lease)
        return result
    }

    func remove(_ lease: Int64) async throws -> StopResult {
        removed.append(lease)
        return result
    }
}
