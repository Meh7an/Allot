import AllotContract

/// The answers of every running card to a resize (the strip's More, Keep and Pin): the request
/// in flight, and the refusal that stays until the next answer or until the job goes. An answer
/// that went through leaves nothing here; allotd's next state carries its hold.
public final class JobAnswers {
    private var answers: [Int64: AnswerView] = [:]

    public init() {}

    /// The cards with an answer under way or refused.
    public var views: [Int64: AnswerView] {
        answers
    }

    /// Whether an answer for the job is on its way to allotd.
    public func isSending(_ lease: Int64) -> Bool {
        answers[lease]?.phase == .sending
    }

    /// A press of More, Keep or Pin.
    ///
    /// - Returns: True when the caller sends the request to allotd and reports back with
    ///   ``finished(_:_:)``; false while an answer for the job is already on its way.
    @discardableResult
    public func press(_ lease: Int64) -> Bool {
        if isSending(lease) {
            return false
        }
        answers[lease] = AnswerView(phase: .sending)
        return true
    }

    /// allotd's answer to a request ``press(_:)`` sent.
    public func finished(_ lease: Int64, _ result: AnswerResult) {
        guard isSending(lease) else {
            return
        }
        answers[lease] = result.answered
            ? nil : AnswerView(phase: .failed, message: result.text)
    }

    /// Takes a poll's live state: a refusal is dropped once its job has left the running list.
    /// An answer still on its way stays, so its card keeps reading Answering….
    public func observe(_ state: UiState) {
        let running = Set(state.active.map(\.lease.id))
        for (lease, answer) in answers where answer.phase == .failed && !running.contains(lease) {
            answers[lease] = nil
        }
    }
}
