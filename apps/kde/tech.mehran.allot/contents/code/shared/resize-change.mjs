// Generated from apps/gnome/allot@mehran.tech/lib/resize-change.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import * as format from "./format.mjs";
/** @import { LeaseResize } from "../contract.g.mjs" */
/**
 * One resource a resize changed.
 *
 * @typedef {object} Part
 * @property {string} sizes
 *   Before and after: `8 → 3.5 cores`.
 * @property {boolean} grew
 * @property {string} used
 *   The measured use on the card's line, or empty.
 * @property {string} usedText
 *   The measured use in the tooltip, or empty.
 */
/**
 * What one resize did to a lease's cores and RAM, as the card words it. One check can lower one
 * and raise the other, so each takes its verb from its own numbers and not from the cause.
 */
export class ResizeChange {
    /** @param {LeaseResize} resize */
    constructor(resize) {
        this.isMeasured = resize.cause === "measured_below" || resize.cause === "measured_above";
        this._parts = [coresPart(resize), ramPart(resize)].filter((part) => part !== null);
    }
    /** `Lowered` or `Raised`; `Resized` for an answer, or when cores and RAM went different ways. */
    get verb() {
        if (!this.isMeasured || !this._sameWay) {
            return "Resized";
        }
        return this._parts.some((part) => part.grew) ? "Raised" : "Lowered";
    }
    /**
     * The card's line: `Lowered 8 → 3.5 cores · used ~2.6`, `Raised 2 → 4 GB · used up to 3.4`, or
     * `Lowered 8 → 3.5 cores · raised 2 → 4 GB` with the use in the tooltip.
     */
    get line() {
        var _a;
        var _b;
        if (this.isMeasured && !this._sameWay) {
            const changes = this._parts.map((part) => `${part.grew ? "raised" : "lowered"} ${part.sizes}`);
            const line = changes.join(" · ");
            return line.charAt(0).toUpperCase() + line.slice(1);
        }
        const used = this.isMeasured && this._parts.length === 1 ? ((_b = (_a = this._parts[0]) === null || _a === void 0 ? void 0 : _a.used) !== null && _b !== void 0 ? _b : "") : "";
        return `${this.verb} ${this._sizes}${used === "" ? "" : ` · used ${used}`}`;
    }
    /** The line without a verb that says why: `Resized 8 → 3.5 cores · 2 → 4 GB`. */
    get plainLine() {
        return `Resized ${this._sizes}`;
    }
    /** A tooltip line with what was used, when the card's line leaves it out; otherwise empty. */
    get usedInTooltip() {
        const used = this._parts.map((part) => part.usedText).filter((text) => text !== "");
        return this.isMeasured && this._parts.length > 1 && used.length > 0
            ? `\nUsed ${used.join(" and ")}`
            : "";
    }
    get _sameWay() {
        return this._parts.every((part) => { var _a; return part.grew === ((_a = this._parts[0]) === null || _a === void 0 ? void 0 : _a.grew); });
    }
    get _sizes() {
        return this._parts.map((part) => part.sizes).join(" · ");
    }
}
/**
 * What a resize changed, at its size before: `8 cores`, `2 GB of RAM`, or both.
 *
 * @param {LeaseResize} resize
 * @returns {string}
 */
export function sizeBefore(resize) {
    var _a;
    var _b;
    return format.sizeText(changedCores(resize) ? resize.from_cores : null, (_b = (_a = changedRam(resize)) === null || _a === void 0 ? void 0 : _a.from) !== null && _b !== void 0 ? _b : null);
}
/**
 * @param {LeaseResize} resize
 * @returns {Part | null}
 */
function coresPart(resize) {
    if (!changedCores(resize)) {
        return null;
    }
    const used = resize.measured_cores === null ? null : format.oneDecimal(resize.measured_cores);
    return {
        sizes: `${format.upToOneDecimal(resize.from_cores)} → ${format.cores(resize.to_cores)}`,
        grew: resize.to_cores > resize.from_cores,
        used: used === null ? "" : `~${used}`,
        usedText: used === null ? "" : `about ${used} cores`,
    };
}
/**
 * @param {LeaseResize} resize
 * @returns {Part | null}
 */
function ramPart(resize) {
    const ram = changedRam(resize);
    if (ram === null) {
        return null;
    }
    // A peak, where the measured cores are a mean.
    const used = resize.measured_ram_mb === null ? null : format.gigabytes(resize.measured_ram_mb);
    return {
        sizes: `${format.size(ram.from)} → ${format.size(ram.to)} GB`,
        grew: ram.to > ram.from,
        used: used === null ? "" : `up to ${used}`,
        usedText: used === null ? "" : `up to ${used} GB of RAM`,
    };
}
/**
 * A resize that left RAM alone always changed the cores.
 *
 * @param {LeaseResize} resize
 * @returns {boolean}
 */
function changedCores(resize) {
    return resize.from_cores !== resize.to_cores || changedRam(resize) === null;
}
/**
 * @param {LeaseResize} resize
 * @returns {{ from: number, to: number } | null}
 */
function changedRam(resize) {
    const { from_ram_mb: from, to_ram_mb: to } = resize;
    return from === null || to === null || from === to ? null : { from, to };
}
