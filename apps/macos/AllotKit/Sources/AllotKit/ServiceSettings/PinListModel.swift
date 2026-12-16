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

    /// The RAM every run of the job reserves, in MB; `nil` when the pin holds cores only.
    public let ramMb: UInt64?
}

/// The pinned jobs: a list shown one row per pin, with its cores and RAM edited in place and
/// each pin removable, and written whole on every change. Pins are added by answering a resize,
/// so there is no add.
@MainActor
public final class PinListModel: ValueModel {
    public let control: SettingControl.PinList

    private static let coresKey = "cores"
    private static let ramKey = "ram_mb"

    // What is wrong with a number a row was given; the saved value stays as it was.
    private var rowIssues: [Cell: ValueIssue] = [:]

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
            return PinRow(
                job: pin.job,
                command: command,
                project: project,
                cores: Double(pin.cores),
                ramMb: pin.ramMb)
        }
    }

    /// The row of `job` as it is now, or `nil` once it is unpinned.
    public func row(_ job: String) -> PinRow? {
        rows.first { $0.job == job }
    }

    /// Whether pins have a RAM field; an older allotd does not describe one.
    public var hasRam: Bool {
        numberField(Self.ramKey) != nil
    }

    /// What is wrong with the cores last entered for `job`, or `nil`.
    public func coresIssue(_ job: String) -> ValueIssue? {
        shownIssue(of: Cell(job: job, field: Self.coresKey))
    }

    /// What is wrong with the RAM last entered for `job`, or `nil`.
    public func ramIssue(_ job: String) -> ValueIssue? {
        shownIssue(of: Cell(job: job, field: Self.ramKey))
    }

    /// Commits the cores the user entered for a job: on Enter, on leaving the field, or on a
    /// spin step. A value that cannot be saved shows its issue and sends nothing.
    public func setCores(_ job: String, _ cores: Double) {
        edit(Cell(job: job, field: Self.coresKey), issue: check(cores, Self.coresKey)) { pin in
            Contract.pin(job: job, cores: cores, ramMb: pin.ramMb)
        }
    }

    /// Commits the RAM the user entered for a job, as `setCores(_:_:)` does its cores.
    ///
    /// - Parameters:
    ///   - job: The pinned job.
    ///   - shown: The number in `unit`, or `nil` for an emptied box, which pins the cores only.
    ///   - unit: The unit the box shows.
    public func setRam(_ job: String, _ shown: Double?, in unit: NumberUnit) {
        // The file holds whole megabytes; a size entered in GB is rounded to them.
        let megabytes = shown.map { ($0 * unit.factor + 0.5).rounded(.down) }
        let problem = megabytes.flatMap { check($0, Self.ramKey) }
        edit(Cell(job: job, field: Self.ramKey), issue: problem) { pin in
            Contract.pin(
                job: job,
                cores: Double(pin.cores),
                ramMb: megabytes.map { Contract.whole($0) })
        }
    }

    /// Unpins a job; saved at once.
    public func remove(_ job: String) {
        guard pinList.contains(where: { $0.job == job }) else {
            return
        }
        clearIssue(Cell(job: job, field: Self.coresKey))
        clearIssue(Cell(job: job, field: Self.ramKey))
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
        let kept = rowIssues.filter { jobs.contains($0.key.job) }
        if kept.count != rowIssues.count {
            rowIssues = kept
            shownRevision += 1
        }
    }

    // What is wrong with `value` for a pin, by the rules of the field's number.
    private func check(_ value: Double, _ key: String) -> ValueIssue? {
        guard let field = numberField(key) else {
            return value.isFinite && value > 0 ? nil : .notANumber
        }
        return NumberModel(spec: field, host: nil, value: nil).check(value)
    }

    private func numberField(_ key: String) -> SettingSpec? {
        control.fields.first { field in
            guard case .number = field.control else {
                return false
            }
            return field.key == key
        }
    }

    // Writes the list with the cell's pin changed; with an issue it shows that and sends nothing.
    private func edit(_ cell: Cell, issue: ValueIssue?, change: (ResizePin) -> ResizePin) {
        guard let index = pinList.firstIndex(where: { $0.job == cell.job }) else {
            return
        }
        if let issue {
            rowIssues[cell] = issue
            shownRevision += 1
            return
        }
        clearIssue(cell)
        var pins = pinList
        pins[index] = change(pins[index])
        if pins != pinList {
            write(pins, now: false)
        }
    }

    private func shownIssue(of cell: Cell) -> ValueIssue? {
        _ = shownRevision
        return rowIssues[cell]
    }

    private func clearIssue(_ cell: Cell) {
        if rowIssues.removeValue(forKey: cell) != nil {
            shownRevision += 1
        }
    }

    private func write(_ pins: [ResizePin], now: Bool) {
        apply(.pins(pins), issue: nil, now: now, change: Contract.setPins(pins))
    }

    /// One number of one pin.
    private struct Cell: Hashable {
        let job: String
        let field: String
    }
}

/// The sentences of the Pinned jobs card.
public enum PinsText {
    public static let empty = "No job is pinned. Answer a resize with Pin, or run allot pins set."

    /// The note under an empty RAM box.
    public static let coresOnly = "Empty: pins the cores only"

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
