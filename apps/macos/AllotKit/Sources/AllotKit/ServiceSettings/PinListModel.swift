import AllotContract
import Foundation

/// One pinned job as its row shows it.
public struct PinRow: Sendable, Equatable {
    /// The job's fingerprint, whole: its command, `|`, and its working directory.
    public let job: String

    /// The job's text before its last `|`.
    public let command: String

    /// The project folder of the text after the last `|`; empty without one.
    public let project: String

    /// The cores every run of the job reserves.
    public let cores: Double
}

/// The pinned jobs: a list shown one row per pin, with its cores edited in place and each pin
/// removable, and written whole on every change. Pins are added by answering a resize, so there
/// is no add.
@MainActor
public final class PinListModel: ValueModel {
    public let control: SettingControl.PinList

    // What is wrong with the cores a row was given, by job; the saved value stays as it was.
    private var rowIssues: [String: ValueIssue] = [:]

    public init(spec: SettingSpec, host: (any ValueHost)?, value: [ResizePin]) {
        guard case .pinList(let control) = spec.control else {
            preconditionFailure("\(spec.key) is not a pin list")
        }
        self.control = control
        super.init(spec: spec, host: host, value: .pins(value))
    }

    /// The pins, in file order.
    public var pinList: [ResizePin] {
        if case .pins(let pins) = value {
            return pins
        }
        return []
    }

    /// The rows, in file order.
    public var rows: [PinRow] {
        pinList.map { pin in
            let (command, project) = Self.split(pin.job)
            return PinRow(job: pin.job, command: command, project: project, cores: Double(pin.cores))
        }
    }

    /// What is wrong with the cores last entered for `job`, or `nil`.
    public func coresIssue(_ job: String) -> ValueIssue? {
        _ = shownRevision
        return rowIssues[job]
    }

    /// Commits the cores the user entered for a job: on Enter, on leaving the field, or on a
    /// spin step. A value that cannot be saved shows its issue and sends nothing.
    public func setCores(_ job: String, _ cores: Double) {
        guard let index = pinList.firstIndex(where: { $0.job == job }) else {
            return
        }
        if let issue = check(cores) {
            rowIssues[job] = issue
            shownRevision += 1
            return
        }
        clearIssue(job)
        guard Double(pinList[index].cores) != Double(Float(cores)) else {
            return
        }
        var pins = pinList
        pins[index] = Contract.pin(job: job, cores: cores, ramMb: pins[index].ramMb)
        write(pins, now: false)
    }

    /// Unpins a job; saved at once.
    public func remove(_ job: String) {
        guard pinList.contains(where: { $0.job == job }) else {
            return
        }
        clearIssue(job)
        write(pinList.filter { $0.job != job }, now: true)
    }

    /// Names the pin, from 1, and its field for `resize.pins[<i>].<field>`.
    public override func describeProblem(_ problemKey: String, _ message: String) -> String {
        guard let (index, fieldKey) = RuleListModel.parse(String(problemKey.dropFirst(key.count)))
        else {
            return super.describeProblem(problemKey, message)
        }
        let field = control.fields.first { $0.key == fieldKey }
        let subject = field.map { " \($0.label)" } ?? ""
        return "Pin \(index + 1):\(subject) \(message)"
    }

    /// What is wrong with `cores` for a pin, by the rules of the cores field's number.
    public func check(_ cores: Double) -> ValueIssue? {
        guard let field = control.fields.first(where: { $0.key == "cores" }),
            case .number = field.control
        else {
            return cores.isFinite && cores > 0 ? nil : .notANumber
        }
        return NumberModel(spec: field, host: nil, value: nil).check(cores)
    }

    /// The command and the project of a job's fingerprint: the text before and after its last
    /// `|`. A job without one is all command.
    public static func split(_ job: String) -> (command: String, project: String) {
        guard let bar = job.lastIndex(of: "|") else {
            return (job, "")
        }
        return (String(job[..<bar]), Format.project(String(job[job.index(after: bar)...])))
    }

    override func loaded() {
        let jobs = Set(pinList.map(\.job))
        let kept = rowIssues.filter { jobs.contains($0.key) }
        if kept.count != rowIssues.count {
            rowIssues = kept
            shownRevision += 1
        }
    }

    private func clearIssue(_ job: String) {
        if rowIssues.removeValue(forKey: job) != nil {
            shownRevision += 1
        }
    }

    private func write(_ pins: [ResizePin], now: Bool) {
        apply(.pins(pins), issue: nil, now: now, change: Contract.setPins(pins))
    }
}

/// The sentences of the Pinned jobs card.
public enum PinsText {
    public static let empty = "No job is pinned. Answer a resize with Pin, or run allot pins set."

    /// The accessible name of a pin's Remove button.
    public static func removeName(_ command: String) -> String {
        "Unpin \(command)"
    }

    /// A pin's row as VoiceOver reads it: "cargo test, allot, 6 cores".
    public static func rowName(_ row: PinRow, cores: String) -> String {
        let project = row.project.isEmpty ? "" : ", \(row.project)"
        return "\(row.command)\(project), \(cores)"
    }
}
