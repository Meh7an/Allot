// Generated from apps/gnome/allot@mehran.tech/lib/update-view.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import { sentence } from "./settings-banners.js";
/** @import { ServiceStatus } from "./results.js" */
/** @import { UpdateStatus } from "../contract.g.mjs" */
// What the popup's update banner and the Settings window's update card say about
// `UiState.update` and offer, as the Windows tray's `UpdateView` does.
/**
 * What a press of Update or Check Now is doing.
 *
 * - `none`: nothing.
 * - `checking`: Check Now was pressed and no poll shows its result yet.
 * - `starting`: Update was accepted, or sent and not yet answered.
 *
 * @typedef {"none" | "checking" | "starting"} UpdateAction
 */
/**
 * What a press of Update or Check Now is still doing, or why it failed.
 *
 * @typedef {object} UpdatePress
 * @property {UpdateAction} pending
 *   The press allotd has not answered, or whose result no poll shows yet.
 * @property {string | null} problem
 *   Why the last press was refused.
 */
/**
 * @typedef {object} UpdateView
 * @property {string} title
 *   The state in a line, or empty while there is nothing to show.
 * @property {string} detail
 *   Why a check, an update or a press failed, or empty.
 * @property {string} checked
 *   When the last check finished, or empty; the Settings card only.
 * @property {string} updateText
 *   The Update button's text, or empty without the button.
 * @property {boolean} canUpdate
 * @property {string} checkText
 *   The Check Now button's text, or empty without the button.
 * @property {boolean} canCheck
 * @property {boolean} banner
 *   The popup shows the banner: a release is out, installing or not installed.
 * @property {boolean} failed
 *   The last update did not finish.
 * @property {readonly string[]} notes
 *   What `allot update` had to say about this panel, such as that it loads at the next login.
 *   Empty once the panel is the installed version, or when it does not know its own.
 */
/** Nothing pressed. */
export const NO_PRESS = Object.freeze(
/** @type {UpdatePress} */ ({ pending: "none", problem: null }));
export const UPDATING_TEXT = "Updating…";
/**
 * How long a panel keeps showing an update under way while allotd restarts and does not answer.
 * It is how long allotd itself reports a finished update as installing.
 */
export const UPDATE_HOLD_MS = 120000;
/**
 * Nothing to show.
 *
 * @type {Readonly<UpdateView>}
 */
export const HIDDEN_UPDATE = Object.freeze({
    title: "",
    detail: "",
    checked: "",
    updateText: "",
    canUpdate: false,
    checkText: "",
    canCheck: false,
    banner: false,
    failed: false,
    notes: Object.freeze(/** @type {string[]} */ ([])),
});
/**
 * @typedef {object} UpdateClock
 * @property {number} nowMs The moment, to tell a check of today from an older one.
 * @property {(ms: number) => string} timeOfDay A time as the user's short time of day.
 */
/**
 * Whether the last state allotd served says an update is under way, so that allotd not answering
 * is its restart rather than a stop.
 *
 * @param {{ update: UpdateStatus | null } | null} state
 * @returns {boolean}
 */
export function isUpdating(state) {
    var _a;
    return ((_a = state === null || state === void 0 ? void 0 : state.update) === null || _a === void 0 ? void 0 : _a.state) === "installing";
}
/**
 * @param {ServiceStatus} status The service status of the latest poll; only a running service
 *   has an update to show.
 * @param {UpdateStatus | null | undefined} update What allotd says, or `null` from one that does
 *   not check.
 * @param {UpdatePress} press
 * @param {string | null} ownVersion This panel's own version, when it knows it.
 * @param {UpdateClock} clock
 * @returns {UpdateView}
 */
export function updateView(status, update, press, ownVersion, clock) {
    if (status !== "running" || update === null || update === undefined) {
        return HIDDEN_UPDATE;
    }
    const view = Object.assign(Object.assign({}, describe(update, press)), { checked: lastChecked(update.checked_at_ms, clock), notes: visibleNotes(update, ownVersion) });
    return press.problem === null ? view : Object.assign(Object.assign({}, view), { detail: sentence(press.problem) });
}
/**
 * @param {UpdateStatus} update
 * @param {UpdatePress} press
 * @returns {UpdateView}
 */
function describe(update, press) {
    var _a;
    const latest = (_a = update.latest) !== null && _a !== void 0 ? _a : "the latest release";
    const checking = press.pending === "checking" || update.state === "checking";
    const idle = press.pending === "none";
    const starting = press.pending === "starting";
    const check = Object.assign(Object.assign({}, HIDDEN_UPDATE), { checkText: checking ? "Checking…" : "Check Now", canCheck: idle && !checking });
    const offer = Object.assign(Object.assign({}, check), { title: `Allot ${latest} is available`, updateText: starting ? UPDATING_TEXT : "Update", canUpdate: idle && !checking, banner: true });
    switch (update.state) {
        case "available":
            return offer;
        case "checking":
            return isNewer(update.latest, update.installed)
                ? offer
                : Object.assign(Object.assign({}, check), { title: "Checking for updates…" });
        case "installing":
            return Object.assign(Object.assign({}, HIDDEN_UPDATE), { title: `Updating to ${latest}…`, updateText: UPDATING_TEXT, banner: true });
        case "install_failed":
            return Object.assign(Object.assign({}, offer), { title: `The update to ${latest} did not finish`, detail: sentence(update.reason), updateText: starting ? UPDATING_TEXT : "Try Again", failed: true });
        case "check_failed":
            return Object.assign(Object.assign({}, check), { title: "Could not check for updates", detail: sentence(update.reason) });
        case "up_to_date":
            return Object.assign(Object.assign({}, check), { title: `Allot ${update.installed} is up to date` });
        case "unchecked":
            return Object.assign(Object.assign({}, check), { title: "Not checked for updates yet" });
        case "disabled":
            return Object.assign(Object.assign({}, HIDDEN_UPDATE), { title: "Update checks are off" });
    }
}
/**
 * The notes belong to the update that brought allotd to its version. A panel that is already at
 * that version has nothing left to say, and one that does not know its own version cannot tell.
 *
 * @param {UpdateStatus} update
 * @param {string | null} ownVersion
 * @returns {readonly string[]}
 */
function visibleNotes(update, ownVersion) {
    return ownVersion === null || ownVersion === update.installed ? [] : update.notes;
}
/**
 * @param {number | null} checkedAtMs
 * @param {UpdateClock} clock
 * @returns {string}
 */
function lastChecked(checkedAtMs, clock) {
    if (checkedAtMs === null) {
        return "";
    }
    const then = new Date(checkedAtMs);
    const time = clock.timeOfDay(checkedAtMs);
    const isToday = then.toDateString() === new Date(clock.nowMs).toDateString();
    return isToday ? `Last checked ${time}` : `Last checked ${then.toLocaleDateString()} ${time}`;
}
/**
 * Whether `latest` is a later release than `installed`, by release numbers alone: only stable
 * releases are offered, so a suffix never decides.
 *
 * @param {string | null} latest
 * @param {string} installed
 * @returns {boolean}
 */
export function isNewer(latest, installed) {
    var _a, _b;
    const offered = release(latest);
    const current = release(installed);
    if (offered === null || current === null) {
        return false;
    }
    for (let index = 0; index < Math.max(offered.length, current.length); index += 1) {
        const difference = ((_a = offered[index]) !== null && _a !== void 0 ? _a : 0) - ((_b = current[index]) !== null && _b !== void 0 ? _b : 0);
        if (difference !== 0) {
            return difference > 0;
        }
    }
    return false;
}
/**
 * @param {string | null} text
 * @returns {number[] | null}
 */
function release(text) {
    const match = /^\d+(\.\d+)*/.exec(text !== null && text !== void 0 ? text : "");
    return match === null ? null : match[0].split(".").map(Number);
}
