import Gio from "gi://Gio";
import GLib from "gi://GLib";
import Meta from "gi://Meta";
import Shell from "gi://Shell";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

import { pickWindow } from "./lib/job-links.js";
import { CancelledError } from "./lib/results.js";

/** @import { HostProcess } from "./contract.g.mjs" */
/** @import { BringOutcome, FolderOutcome } from "./lib/job-links.js" */

Gio._promisify(Gio.File.prototype, "query_info_async");

/**
 * Brings a job's host app forward and opens its folder, from inside the shell: only the shell may
 * activate another app's window on Wayland.
 */
export class AppLinks {
  #cancellable = new Gio.Cancellable();

  /**
   * @param {readonly HostProcess[]} chain
   * @param {string} folder
   * @returns {string | null}
   */
  appName(chain, folder) {
    const window = hostWindow(chain, folder);
    if (window === null) {
      return null;
    }
    return Shell.WindowTracker.get_default().get_window_app(window)?.get_name() || null;
  }

  /**
   * @param {readonly HostProcess[]} chain
   * @param {string} folder
   * @param {() => void} onFound
   * @returns {BringOutcome}
   */
  bring(chain, folder, onFound) {
    // The holder may have ended since the last poll.
    const [holder] = chain;
    if (holder === undefined || !GLib.file_test(`/proc/${holder.pid}`, GLib.FileTest.EXISTS)) {
      return "gone";
    }
    const window = hostWindow(chain, folder);
    if (window === null) {
      return "no-window";
    }
    onFound();
    Main.activateWindow(window);
    return "shown";
  }

  /**
   * @param {string} path
   * @returns {Promise<FolderOutcome>} Rejects only with `CancelledError`.
   */
  async openFolder(path) {
    const folder = Gio.File.new_for_path(path);
    try {
      // The file manager would show an error window of its own for a missing folder.
      await folder.query_info_async(
        Gio.FILE_ATTRIBUTE_STANDARD_TYPE,
        Gio.FileQueryInfoFlags.NONE,
        GLib.PRIORITY_DEFAULT,
        this.#cancellable,
      );
      const context = global.create_app_launch_context(0, -1);
      Gio.AppInfo.launch_default_for_uri(folder.get_uri(), context);
      return "opened";
    } catch (error) {
      if (this.#cancellable.is_cancelled()) {
        throw new CancelledError();
      }
      if (error instanceof GLib.Error && error.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND)) {
        return "missing";
      }
      console.warn(`Allot: cannot open ${path}: ${error.message}`);
      return "failed";
    }
  }

  destroy() {
    this.#cancellable.cancel();
  }
}

/**
 * The window a job's command brings forward, on any workspace.
 *
 * @param {readonly HostProcess[]} chain
 * @param {string} folder
 * @returns {Meta.Window | null}
 */
function hostWindow(chain, folder) {
  // Most recently used first.
  const windows = global.display.get_tab_list(Meta.TabList.NORMAL_ALL, null);
  const listed = windows.map((window) => ({
    pid: window.get_pid(),
    title: window.get_title() ?? "",
  }));
  const index = pickWindow(chain, listed, folder);
  return index === null ? null : windows[index];
}
