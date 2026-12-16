import AllotContract

/// What one resize did to a lease's cores and RAM, as the card words it. One check can lower one
/// and raise the other, so each takes its verb from its own numbers and not from the cause.
struct ResizeChange {
    /// allotd resized the lease from what it measured, not from an answer.
    let isMeasured: Bool

    private let parts: [Part]

    init(_ resize: LeaseResize) {
        isMeasured = resize.cause == .measuredBelow || resize.cause == .measuredAbove
        var parts: [Part] = []
        if Self.changedCores(resize) {
            let used = resize.measuredCores.map { Format.oneDecimal(Double($0)) }
            parts.append(Part(
                sizes: "\(Format.coreCount(resize.fromCores)) → \(Format.cores(resize.toCores))",
                grew: resize.toCores > resize.fromCores,
                used: used.map { "~\($0)" },
                usedText: used.map { "about \($0) cores" }))
        }
        if let ram = Self.changedRam(resize) {
            // A peak, where the measured cores are a mean.
            let used = resize.measuredRamMb.map { Format.gigabytes($0) }
            parts.append(Part(
                sizes: "\(Format.size(ram.from)) → \(Format.size(ram.to)) GB",
                grew: ram.to > ram.from,
                used: used.map { "up to \($0)" },
                usedText: used.map { "up to \($0) GB of RAM" }))
        }
        self.parts = parts
    }

    /// `Lowered` or `Raised`; `Resized` for an answer, or when cores and RAM went different
    /// ways.
    var verb: String {
        guard isMeasured, sameWay else {
            return "Resized"
        }
        return parts[0].grew ? "Raised" : "Lowered"
    }

    /// The card's line: `Lowered 8 → 3.5 cores · used ~2.6`, `Raised 2 → 4 GB · used up to 3.4`,
    /// or `Lowered 8 → 3.5 cores · raised 2 → 4 GB` with the use in the tooltip.
    var line: String {
        guard isMeasured else {
            return plainLine
        }
        if parts.count == 1 {
            let used = parts[0].used.map { " · used \($0)" } ?? ""
            return "\(verb) \(sizes)\(used)"
        }
        if sameWay {
            return "\(verb) \(sizes)"
        }
        return parts[0].grew
            ? "Raised \(parts[0].sizes) · lowered \(parts[1].sizes)"
            : "Lowered \(parts[0].sizes) · raised \(parts[1].sizes)"
    }

    /// The line without a verb that says why: `Resized 8 → 3.5 cores · 2 → 4 GB`.
    var plainLine: String {
        "Resized \(sizes)"
    }

    /// A tooltip line with what was used, when the card's line leaves it out; otherwise empty.
    var usedInTooltip: String {
        let used = parts.compactMap(\.usedText).joined(separator: " and ")
        guard isMeasured, parts.count > 1, !used.isEmpty else {
            return ""
        }
        return "\nUsed \(used)"
    }

    /// What `resize` changed, at its size before: `8 cores`, `2 GB of RAM`, or both.
    static func sizeBefore(_ resize: LeaseResize) -> String {
        Format.sizeText(
            cores: changedCores(resize) ? resize.fromCores : nil,
            ramMb: changedRam(resize)?.from)
    }

    private var sameWay: Bool {
        parts.allSatisfy { $0.grew == parts[0].grew }
    }

    private var sizes: String {
        parts.map(\.sizes).joined(separator: " · ")
    }

    // A resize that left RAM alone always changed the cores.
    private static func changedCores(_ resize: LeaseResize) -> Bool {
        resize.fromCores != resize.toCores || changedRam(resize) == nil
    }

    private static func changedRam(_ resize: LeaseResize) -> (from: UInt64, to: UInt64)? {
        guard let from = resize.fromRamMb, let to = resize.toRamMb, from != to else {
            return nil
        }
        return (from, to)
    }

    private struct Part {
        /// Before and after: `8 → 3.5 cores`.
        let sizes: String

        /// It was raised, not lowered.
        let grew: Bool

        /// The measured use on the card's line, if measured.
        let used: String?

        /// The measured use in the tooltip, if measured.
        let usedText: String?
    }
}
