// Generated from apps/kde/src/app-links.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
var __awaiter = (this && this.__awaiter) || function (thisArg, _arguments, P, generator) {
    function adopt(value) { return value instanceof P ? value : new P(function (resolve) { resolve(value); }); }
    return new (P || (P = Promise))(function (resolve, reject) {
        function fulfilled(value) { try { step(generator.next(value)); } catch (e) { reject(e); } }
        function rejected(value) { try { step(generator["throw"](value)); } catch (e) { reject(e); } }
        function step(result) { result.done ? resolve(result.value) : adopt(result.value).then(fulfilled, rejected); }
        step((generator = generator.apply(thisArg, _arguments || [])).next());
    });
};
import { pickWindow } from "./shared/job-links.mjs";
import { fileExists, fileUrl } from "./io.mjs";
/** @import { HostProcess } from "./contract.g.mjs" */
/** @import { BringOutcome, FolderOutcome } from "./shared/job-links.mjs" */
/** @import { CommandRunner } from "./io.mjs" */
/**
 * A window as Plasma's tasks model lists it.
 *
 * @typedef {object} TaskWindow
 * @property {number} row
 *   Its row in the model, valid until the caller returns.
 * @property {number} pid
 * @property {string} title
 * @property {string} app
 *   The app's display name.
 * @property {number} lastActivated
 *   When it last had the focus; 0 when the model does not say.
 * @property {number} stacking
 *   Its place in the stack, higher for closer to the front.
 */
/**
 * The windows of the desktop, which only QML can list and activate.
 *
 * @typedef {object} TaskWindows
 * @property {() => TaskWindow[]} list
 * @property {(row: number) => void} activate
 *   Also switches to the window's virtual desktop.
 */
/** Brings a job's host app forward and opens its folder, through Plasma's tasks model. */
export class AppLinks {
    /**
     * @param {TaskWindows} windows
     * @param {CommandRunner} runner
     * @param {(url: string) => boolean} openUrl
     */
    constructor(windows, runner, openUrl) {
        /** @type {HostProcess | null} */
        this._ended = null;
        this._windows = windows;
        this._runner = runner;
        this._openUrl = openUrl;
    }
    /**
     * Looks whether the holder still runs, for the next `bring`: it may have ended since the last
     * poll, and QML can only ask through a command, which `bring` cannot wait for.
     *
     * @param {readonly HostProcess[]} chain
     * @returns {Promise<void>}
     */
    check(chain) {
        return __awaiter(this, void 0, void 0, function* () {
            const [holder] = chain;
            if (holder !== undefined) {
                const runs = yield fileExists(this._runner, `/proc/${holder.pid}`);
                this._ended = runs ? null : holder;
            }
        });
    }
    /**
     * @param {readonly HostProcess[]} chain
     * @param {string} folder
     * @returns {string | null}
     */
    appName(chain, folder) {
        var _a;
        return ((_a = this._hostWindow(chain, folder)) === null || _a === void 0 ? void 0 : _a.app) || null;
    }
    /**
     * @param {readonly HostProcess[]} chain
     * @param {string} folder
     * @param {() => void} onFound
     * @returns {BringOutcome}
     */
    bring(chain, folder, onFound) {
        const [holder] = chain;
        if (holder === undefined || this._isEnded(holder)) {
            return "gone";
        }
        const window = this._hostWindow(chain, folder);
        if (window === null) {
            return "no-window";
        }
        onFound();
        this._windows.activate(window.row);
        return "shown";
    }
    /**
     * @param {string} path
     * @returns {Promise<FolderOutcome>}
     */
    openFolder(path) {
        return __awaiter(this, void 0, void 0, function* () {
            // The file manager would show an error window of its own for a missing folder.
            if (!(yield fileExists(this._runner, path))) {
                return "missing";
            }
            return this._openUrl(fileUrl(path)) ? "opened" : "failed";
        });
    }
    /**
     * @param {HostProcess} holder
     * @returns {boolean}
     */
    _isEnded(holder) {
        const ended = this._ended;
        return ended !== null && ended.pid === holder.pid && ended.start_time === holder.start_time;
    }
    /**
     * The window a job's command brings forward, on any virtual desktop.
     *
     * @param {readonly HostProcess[]} chain
     * @param {string} folder
     * @returns {TaskWindow | null}
     */
    _hostWindow(chain, folder) {
        var _a;
        const windows = this._windows.list().sort(byRecency);
        const index = pickWindow(chain, windows, folder);
        return index === null ? null : ((_a = windows[index]) !== null && _a !== void 0 ? _a : null);
    }
}
/**
 * Most recently used first; by the stack where the model has no times.
 *
 * @param {TaskWindow} first
 * @param {TaskWindow} second
 * @returns {number}
 */
function byRecency(first, second) {
    return second.lastActivated - first.lastActivated || second.stacking - first.stacking;
}
