// Generated from apps/gnome/allot@mehran.tech/lib/unleased-text.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import * as format from "./format.mjs";
/** @import { MeasurementGap, SessionNotice, UiSession, UnleasedLoad } from "../contract.g.mjs" */
// The wording of work with no lease and of measurement gaps, shared by the popup and the
// notifications. The Windows tray app's `UnleasedText`.
export const GAPS_PREFIX = "Measurement may be incomplete: ";
/**
 * An unleased load's average and how long it had run by `untilMs`: `3.5 cores for 4 min`.
 *
 * @param {UnleasedLoad} load
 * @param {number} untilMs
 * @returns {string}
 */
export function loadFor(load, untilMs) {
    return `${format.cores(load.cores)} for ${format.minutes((untilMs - load.since_ms) / 1000)}`;
}
/**
 * One session of the No lease line's tooltip:
 * `b81d44f0 · ml-trainer · about 3.5 cores for 4 min · python.exe · Claude was told`.
 *
 * @param {UiSession} session
 * @param {SessionNotice} notice The session's open unleased-load notice.
 * @param {number} nowMs
 * @returns {string}
 */
export function details(session, notice, nowMs) {
    const parts = [format.shortId(session.session)];
    const project = format.project(session.cwd);
    if (project !== "") {
        parts.push(project);
    }
    if (notice.load !== null) {
        parts.push(`about ${loadFor(notice.load, nowMs)}`);
        if (notice.load.busiest !== null) {
            parts.push(notice.load.busiest.name);
        }
    }
    parts.push(notice.delivered_at_ms === null ? "Claude not told yet" : "Claude was told");
    return parts.join(" · ");
}
/**
 * Why a session's usage may be missing load, or empty when its measurement is complete.
 *
 * @param {MeasurementGap[]} missing
 * @returns {string}
 */
export function gaps(missing) {
    const causes = [...new Set(missing.map(gapText))];
    return causes.length === 0 ? "" : GAPS_PREFIX + causes.join("; ");
}
/**
 * @param {MeasurementGap} gap
 * @returns {string}
 */
function gapText(gap) {
    var _a, _b;
    switch (gap.cause) {
        case "no_holder_job":
            return "the session is not in a job, so work that leaves its tree is missed";
        case "left_job":
            return `${(_a = gap.name) !== null && _a !== void 0 ? _a : "a process"} left the session's job, so what it starts is missed`;
        case "launcher":
            return `${(_b = gap.name) !== null && _b !== void 0 ? _b : "a launcher"} may run work outside the session`;
        case "unknown":
            return "allotd reports a cause this panel does not know";
    }
}
