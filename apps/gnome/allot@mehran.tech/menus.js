import St from "gi://St";

import * as Main from "resource:///org/gnome/shell/ui/main.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";

import {
  MENU_COPY_COMMAND,
  MENU_COPY_FOLDER_PATH,
  MENU_OPEN_FOLDER,
  menuShowText,
} from "./lib/job-links.js";
import { SETTINGS_TITLE, serviceMenuItem } from "./lib/service-menu.js";

/** @import { PopupModel } from "./lib/popup-model.js" */
/** @import { JobRow } from "./lib/snapshot.js" */

/** The menu of a job card, one for all cards. An item that cannot act stays, greyed out. */
export class JobCardMenu {
  menu;
  #show;
  #openFolder;
  #copyFolderPath;
  /** @type {JobRow | null} */
  #row = null;

  /**
   * @param {object} options
   * @param {(lease: number) => void} options.onShow
   * @param {(lease: number) => void} options.onOpenFolder
   */
  constructor(options) {
    this.menu = new PopupMenu.PopupMenu(Main.layoutManager.dummyCursor, 0, St.Side.TOP);
    this.#show = this.#addItem("", (row) => options.onShow(row.id));
    this.#openFolder = this.#addItem(MENU_OPEN_FOLDER, (row) => options.onOpenFolder(row.id));
    this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
    this.#addItem(MENU_COPY_COMMAND, (row) => copy(row.command));
    this.#copyFolderPath = this.#addItem(MENU_COPY_FOLDER_PATH, (row) =>
      copy(row.session.projectPath),
    );
  }

  /**
   * @param {JobRow} row
   * @param {string | null} app
   * @param {{ x: number, y: number, width: number, height: number }} anchor
   */
  open(row, app, anchor) {
    this.#row = row;
    this.#show.label.text = menuShowText(app);
    this.#show.setSensitive(row.links.command);
    this.#openFolder.setSensitive(row.links.folder);
    this.#copyFolderPath.setSensitive(row.links.folder);
    Main.layoutManager.setDummyCursorGeometry(anchor.x, anchor.y, anchor.width, anchor.height);
    this.menu.open();
  }

  destroy() {
    this.menu.destroy();
  }

  /**
   * @param {string} title
   * @param {(row: JobRow) => void} onPress
   * @returns {InstanceType<typeof PopupMenu.PopupMenuItem>}
   */
  #addItem(title, onPress) {
    return this.menu.addAction(title, () => {
      if (this.#row !== null) {
        onPress(this.#row);
      }
    });
  }
}

/** @param {string} text */
function copy(text) {
  St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, text);
}

export class MoreOptionsMenu {
  menu;
  #model;
  #service;

  /**
   * @param {object} options
   * @param {St.Widget} options.source
   * @param {PopupModel} options.model
   * @param {() => void} options.onSettings
   * @param {() => void} options.onService
   * @param {() => void} options.onOpenLogs
   */
  constructor(options) {
    this.#model = options.model;
    this.menu = new PopupMenu.PopupMenu(options.source, 0.5, St.Side.TOP);
    this.menu.addAction(SETTINGS_TITLE, options.onSettings);
    this.#service = this.menu.addAction("", options.onService);
    this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
    this.menu.addAction("Open Logs", options.onOpenLogs);
    this.sync();
  }

  sync() {
    const service = serviceMenuItem(this.#model.status);
    this.#service.label.text = service.title;
    this.#service.setSensitive(service.action !== "none");
  }

  destroy() {
    this.menu.destroy();
  }
}

/**
 * There is no Launch at Login, because the shell starts the extension, and no Quit, because an
 * extension is turned off from GNOME's Extensions app.
 */
export class PanelContextMenu {
  menu;
  #summary;
  #service;
  /** @type {() => void} */
  #onService;

  /**
   * @param {object} options
   * @param {St.Widget} options.source
   * @param {() => void} options.onSettings
   * @param {() => void} options.onService
   * @param {() => void} options.onOpenLogs
   */
  constructor(options) {
    this.#onService = options.onService;
    this.menu = new PopupMenu.PopupMenu(options.source, 0.5, St.Side.TOP);
    this.#summary = new PopupMenu.PopupMenuItem("", { reactive: false });
    this.menu.addMenuItem(this.#summary);
    this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
    this.menu.addAction(SETTINGS_TITLE, options.onSettings);
    this.#service = this.menu.addAction("", () => this.#onService());
    this.menu.addAction("Open Logs", options.onOpenLogs);
  }

  /**
   * @param {string} summary
   * @param {import("./lib/service-menu.js").ServiceMenuItem} service
   */
  sync(summary, service) {
    this.#summary.label.text = summary;
    this.#service.label.text = service.title;
    this.#service.setSensitive(service.action !== "none");
  }

  destroy() {
    this.menu.destroy();
  }
}
