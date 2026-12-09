import AllotContract

/// What allotd answered an answer to a resize from the panel.
public struct AnswerResult: Sendable, Equatable {
    /// allotd took the answer.
    public let answered: Bool

    /// Answered: the cores the lease holds after the answer.
    public let cores: Float?

    /// Not answered: why not, as allotd or the client words it; empty otherwise.
    public let text: String

    public init(answered: Bool, cores: Float? = nil, text: String = "") {
        self.answered = answered
        self.cores = cores
        self.text = text
    }

    public static func taken(_ response: AnswerResponse) -> AnswerResult {
        AnswerResult(answered: true, cores: response.lease.profile.cores)
    }

    public static func refused(_ why: String) -> AnswerResult {
        AnswerResult(answered: false, text: why)
    }

    /// What VoiceOver announces for an answer that went through: `cargo kept at 8 cores`.
    public func announcement(_ answer: ResizeAnswer, name: String) -> String {
        let size = cores.map(Format.cores) ?? "its size"
        return switch answer {
        case .keep: "\(name) kept at \(size)"
        case .pin: "\(name) pinned to \(size)"
        case .more: "\(name) grew to \(size)"
        }
    }
}

/// Answers a resize on the user's behalf: ``DaemonClient``, or a fake in the tests.
public protocol JobAnswerer: Sendable {
    /// `POST /leases/{id}/answer`.
    ///
    /// - Throws: Only `CancellationError`.
    func answer(_ lease: Int64, _ answer: ResizeAnswer) async throws -> AnswerResult
}
