#if DEBUG
import AllotKit
import Foundation

/// Debug `--beside`: the app runs next to the installed one on the real allotd. An allotd from
/// before the job links sends no `host_chain` and no `cwd_openable`, so this fills them the way
/// a newer allotd does: the holder and its running parents, nearest first, at most 16; a cwd is
/// openable when it is not empty and was not clipped. A field allotd sends is left alone.
struct BesideTransport: HTTPTransport {
    private static let chainCap = 16
    private static let maxCwdChars = 4096
    private static let clipMark = Unicode.Scalar(0x2026).map(String.init) ?? ""

    private let inner = URLSessionTransport()

    static func requested(in arguments: [String]) -> Bool {
        arguments.contains("--beside")
    }

    func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let (data, response) = try await inner.send(request)
        guard response.statusCode == 200, request.url?.path.hasSuffix("ui/state") == true,
            var state = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else {
            return (data, response)
        }
        Self.fill(&state)
        return ((try? JSONSerialization.data(withJSONObject: state)) ?? data, response)
    }

    private static func fill(_ state: inout [String: Any]) {
        if var active = state["active"] as? [[String: Any]] {
            for index in active.indices where active[index]["host_chain"] == nil {
                let lease = active[index]["lease"] as? [String: Any]
                let holder = lease?["holder"] as? [String: Any]
                active[index]["host_chain"] = chain(
                    from: (holder?["pid"] as? NSNumber)?.uint32Value ?? 0,
                    startTime: (holder?["pid_start_time"] as? NSNumber)?.uint64Value ?? 0)
            }
            state["active"] = active
        }
        for key in ["sessions", "recent"] {
            guard var rows = state[key] as? [[String: Any]] else {
                continue
            }
            for index in rows.indices where rows[index]["cwd_openable"] == nil {
                rows[index]["cwd_openable"] = openable(rows[index]["cwd"] as? String)
            }
            state[key] = rows
        }
    }

    private static func openable(_ cwd: String?) -> Bool {
        guard let cwd, !cwd.isEmpty else {
            return false
        }
        return !(cwd.count == maxCwdChars && cwd.hasSuffix(clipMark))
    }

    // A parent that started after its child is a reused PID, so the walk stops there.
    private static func chain(from pid: UInt32, startTime: UInt64) -> [[String: Any]] {
        guard pid != 0, Processes.isRunning(pid: pid, startTime: startTime),
            var process = Processes.info(Int32(bitPattern: pid))
        else {
            return []
        }
        var chain: [[String: Any]] = []
        while chain.count < chainCap {
            chain.append([
                "pid": process.pid, "start_time": process.startTime, "name": process.name,
                "exe": Processes.path(process.pid) ?? NSNull(),
            ])
            guard process.parent > 0, let parent = Processes.info(process.parent),
                parent.startTime <= process.startTime
            else {
                break
            }
            process = parent
        }
        return chain
    }
}
#endif
