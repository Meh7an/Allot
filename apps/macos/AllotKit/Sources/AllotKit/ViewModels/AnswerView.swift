import AllotContract

public enum AnswerPhase: Sendable, Equatable {
    /// The answer is on its way to allotd; the strip is hidden and the line reads `Answering…`.
    case sending

    /// allotd refused or did not answer; the line says why in red and the strip comes back.
    case failed
}

/// What this panel is doing to one running job's resize, as its card shows it. An answer that
/// went through leaves no state: the next poll carries the hold.
public struct AnswerView: Sendable, Equatable {
    public let phase: AnswerPhase

    /// Failed: why not.
    public let message: String

    public init(phase: AnswerPhase, message: String = "") {
        self.phase = phase
        self.message = message
    }
}

/// One button of a card's answer strip.
public struct AnswerButton: Sendable, Equatable {
    /// What a press sends.
    public let answer: ResizeAnswer

    /// The button's text, for example `Pin 8 cores · 4 GB`.
    public let label: String

    /// The accessible name, for example `Pin cargo to 8 cores and 4 GB of RAM`.
    public let name: String

    /// What the answer does.
    public let tooltip: String
}

/// The buttons under a card's resize line: More, Keep and Pin, left to right.
public struct AnswerStrip: Sendable, Equatable {
    /// Grow to the asked cores and RAM; `nil` when the job already holds both.
    public let more: AnswerButton?

    /// Go back to the size before allotd's resize.
    public let keep: AnswerButton

    /// Pin the asked cores and RAM for every run of the job.
    public let pin: AnswerButton

    /// The shown buttons, left to right.
    public var buttons: [AnswerButton] {
        [more, keep, pin].compactMap { $0 }
    }
}
