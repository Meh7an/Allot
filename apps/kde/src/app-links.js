import { pickWindow } from "../../gnome/allot@mehran.tech/lib/job-links.js";
import { fileExists, fileUrl } from "./io.js";

/** @import { HostProcess } from "../../gnome/allot@mehran.tech/contract.g.mjs" */
/** @import { BringOutcome, FolderOutcome } from "../../gnome/allot@mehran.tech/lib/job-links.js" */
/** @import { CommandRunner } from "./io.js" */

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
  #windows;
  #runner;
  #openUrl;
  /** @type {HostProcess | null} */
  #ended = null;

  /**
   * @param {TaskWindows} windows
   * @param {CommandRunner} runner
   * @param {(url: string) => boolean} openUrl
   */
  constructor(windows, runner, openUrl) {
    this.#windows = windows;
    this.#runner = runner;
    this.#openUrl = openUrl;
  }

  /**
   * Looks whether the holder still runs, for the next `bring`: it may have ended since the last
   * poll, and QML can only ask through a command, which `bring` cannot wait for.
   *
   * @param {readonly HostProcess[]} chain
   * @returns {Promise<void>}
   */
  async check(chain) {
    const [holder] = chain;
    if (holder !== undefined) {
      const runs = await fileExists(this.#runner, `/proc/${holder.pid}`);
      this.#ended = runs ? null : holder;
    }
  }

  /**
   * @param {readonly HostProcess[]} chain
   * @param {string} folder
   * @returns {string | null}
   */
  appName(chain, folder) {
    return this.#hostWindow(chain, folder)?.app || null;
  }

  /**
   * @param {readonly HostProcess[]} chain
   * @param {string} folder
   * @param {() => void} onFound
   * @returns {BringOutcome}
   */
  bring(chain, folder, onFound) {
    const [holder] = chain;
    if (holder === undefined || this.#isEnded(holder)) {
      return "gone";
    }
    const window = this.#hostWindow(chain, folder);
    if (window === null) {
      return "no-window";
    }
    onFound();
    this.#windows.activate(window.row);
    return "shown";
  }

  /**
   * @param {string} path
   * @returns {Promise<FolderOutcome>}
   */
  async openFolder(path) {
    // The file manager would show an error window of its own for a missing folder.
    if (!(await fileExists(this.#runner, path))) {
      return "missing";
    }
    return this.#openUrl(fileUrl(path)) ? "opened" : "failed";
  }

  /**
   * @param {HostProcess} holder
   * @returns {boolean}
   */
  #isEnded(holder) {
    const ended = this.#ended;
    return ended !== null && ended.pid === holder.pid && ended.start_time === holder.start_time;
  }

  /**
   * The window a job's command brings forward, on any virtual desktop.
   *
   * @param {readonly HostProcess[]} chain
   * @param {string} folder
   * @returns {TaskWindow | null}
   */
  #hostWindow(chain, folder) {
    const windows = this.#windows.list().sort(byRecency);
    const index = pickWindow(chain, windows, folder);
    return index === null ? null : (windows[index] ?? null);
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
