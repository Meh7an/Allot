// Generated from apps/gnome/allot@mehran.tech/lib/job-links.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
// Which of a job card's texts are links, and which window its command line brings forward. The
// shell calls stay in the panels; the tests run the shared table in
// contract/text-fixtures/job-links.json, as the tray and the macOS app do.
/** @import { HostProcess } from "../contract.g.mjs" */
/**
 * The kind of row a card shows. `recent` covers finished runs: a folder but no holder.
 *
 * @typedef {"active" | "queued" | "recent"} LinkRow
 */
/**
 * @typedef {object} JobLinks
 * @property {boolean} command
 *   The command line brings the host app forward.
 * @property {boolean} folder
 *   The project name opens the folder.
 */
/**
 * A window as the shell lists it: GNOME's tab list or KDE's tasks model, normal windows only.
 *
 * @typedef {object} HostWindow
 * @property {number} pid
 *   The process that owns the window.
 * @property {string} title
 */
// A folder name hits only when it stands alone in the title: between these characters,
// whitespace or the title's ends. So "api" does not hit "rapid-notes".
const BOUNDARIES = "/\\:-—·|()[]@~";
/**
 * The link states of one card. The command is a link only for an active job whose host chain is
 * not empty, since allotd empties it once the holder stops running. A text that is not a link
 * reads as plain text and its menu item is greyed out.
 *
 * @param {LinkRow} row
 * @param {readonly HostProcess[]} hostChain
 * @param {boolean} cwdOpenable
 *   The `cwd_openable` flag of the session or recent run.
 * @param {boolean} appGone
 *   The last click found the app gone, so the command turns plain before the next update.
 * @returns {JobLinks}
 */
export function jobLinks(row, hostChain, cwdOpenable, appGone) {
    return { command: row === "active" && hostChain.length > 0 && !appGone, folder: cwdOpenable };
}
/**
 * The window a job's command line brings forward: the nearest process of the host chain that
 * owns a window, then among its windows the first whose title names the project folder, else
 * the most recent.
 *
 * @param {readonly HostProcess[]} chain
 *   The job's host chain, nearest first.
 * @param {readonly HostWindow[]} windows
 *   Every window, most recent first.
 * @param {string | null} folder
 *   The project folder's path.
 * @returns {number | null}
 *   The index in `windows`, or `null` for none.
 */
export function pickWindow(chain, windows, folder) {
    var _a;
    const name = folderName(folder);
    for (const host of chain) {
        /** @type {number[]} */
        const owned = [];
        windows.forEach((window, index) => {
            if (window.pid === host.pid) {
                owned.push(index);
            }
        });
        const first = owned[0];
        if (first === undefined) {
            continue;
        }
        return (_a = owned.find((index) => { var _a; var _b; return titleNamesFolder((_b = (_a = windows[index]) === null || _a === void 0 ? void 0 : _a.title) !== null && _b !== void 0 ? _b : "", name); })) !== null && _a !== void 0 ? _a : first;
    }
    return null;
}
/**
 * The last segment of a path, split at either slash, or empty.
 *
 * @param {string | null} path
 * @returns {string}
 */
export function folderName(path) {
    const trimmed = (path !== null && path !== void 0 ? path : "").replace(/[/\\]+$/, "");
    return trimmed.slice(Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\")) + 1);
}
/**
 * Whether a window title names the folder as a whole segment, ignoring case.
 *
 * @param {string} title
 * @param {string} name
 * @returns {boolean}
 */
export function titleNamesFolder(title, name) {
    if (name === "") {
        return false;
    }
    const text = title.toLowerCase();
    const needle = name.toLowerCase();
    for (let at = text.indexOf(needle); at >= 0; at = text.indexOf(needle, at + 1)) {
        const end = at + needle.length;
        if (isBoundary(text[at - 1]) && isBoundary(text[end])) {
            return true;
        }
    }
    return false;
}
/**
 * @param {string | undefined} char
 *   `undefined` past either end of the title, which counts as a boundary.
 * @returns {boolean}
 */
function isBoundary(char) {
    return char === undefined || /\s/.test(char) || BOUNDARIES.includes(char);
}
/**
 * How bringing a job's host app forward ended.
 *
 * - `shown`: a window of the app came to the front.
 * - `gone`: the lease holder no longer runs, so neither does the app the job ran in.
 * - `no-window`: the holder runs, but no process of its host chain owns a window.
 *
 * @typedef {"shown" | "gone" | "no-window"} BringOutcome
 */
/**
 * How opening the project folder ended.
 *
 * @typedef {"opened" | "missing" | "failed"} FolderOutcome
 */
/**
 * Brings a job's host app forward and opens its folder; the panel supplies it, the tests fake it.
 *
 * @typedef {object} JobLinker
 * @property {(chain: readonly HostProcess[], folder: string) => string | null} appName
 *   The display name of the app whose window the command would bring forward.
 * @property {(chain: readonly HostProcess[], folder: string, onFound: () => void) =>
 *   BringOutcome} bring
 *   Calls `onFound` once it has a window, right before that window comes forward.
 * @property {(path: string) => Promise<FolderOutcome>} openFolder
 */
/**
 * What the panel itself knows about its cards' links, by lease, beyond allotd's state.
 *
 * @typedef {object} LinkState
 * @property {ReadonlySet<number>} appGone
 *   The last click found the app gone; the command stays plain until the next poll.
 * @property {ReadonlyMap<number, string>} notes
 *   The failure notes still showing.
 */
/** How long a failure note replaces the card's detail line. */
export const NOTE_MS = 4000;
/** The tooltip line of the project name. */
export const OPEN_FOLDER = "Open folder";
/** The card menu's words, in the title case both desktops use for menus. */
export const MENU_OPEN_FOLDER = "Open Folder";
export const MENU_COPY_COMMAND = "Copy Command";
export const MENU_COPY_FOLDER_PATH = "Copy Folder Path";
/**
 * The command's tooltip line.
 *
 * @param {string | null} app
 * @returns {string} For example `Show Terminal`.
 */
export function showText(app) {
    return `Show ${app !== null && app !== void 0 ? app : "app"}`;
}
/**
 * The card menu's first item.
 *
 * @param {string | null} app
 * @returns {string}
 */
export function menuShowText(app) {
    return `Show ${app !== null && app !== void 0 ? app : "App"}`;
}
/**
 * What a screen reader says after the project name: the action, then the path.
 *
 * @param {string} path
 * @param {string} home The home folder, which the path shows as `~`.
 * @returns {string}
 */
export function openFolderDescription(path, home) {
    const root = home.replace(/\/+$/, "");
    const inHome = root !== "" && (path === root || path.startsWith(`${root}/`));
    return `${OPEN_FOLDER}, ${inHome ? `~${path.slice(root.length)}` : path}`;
}
/**
 * @param {BringOutcome} outcome
 * @param {string | null} app
 * @returns {string} The failure note, or empty when the app came forward.
 */
export function bringNote(outcome, app) {
    switch (outcome) {
        case "shown":
            return "";
        case "gone":
            return `${app !== null && app !== void 0 ? app : "The app"} is no longer running`;
        case "no-window":
            return `${app !== null && app !== void 0 ? app : "The app"} has no window to show`;
    }
}
/**
 * @param {FolderOutcome} outcome
 * @param {string} name The project folder's name, as the strip shows it.
 * @returns {string} The failure note, or empty when the folder opened.
 */
export function folderNote(outcome, name) {
    switch (outcome) {
        case "opened":
            return "";
        case "missing":
            return `The folder ${name} no longer exists`;
        case "failed":
            return `Couldn't open ${name}`;
    }
}
