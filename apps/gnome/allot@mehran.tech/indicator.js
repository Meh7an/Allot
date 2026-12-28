import Clutter from "gi://Clutter";
import Gio from "gi://Gio";
import GObject from "gi://GObject";
import St from "gi://St";

import * as PanelMenu from "resource:///org/gnome/shell/ui/panelMenu.js";

import { APP_NAME, accessibleName, iconFile } from "./lib/indicator-status.js";

/** @import { IndicatorStatus } from "./lib/indicator-status.js" */

const ACTIVATING_KEYS = [Clutter.KEY_Return, Clutter.KEY_KP_Enter, Clutter.KEY_space];

/**
 * The panel button. It has no menu of its own: a press opens or closes the Allot popup, which
 * the extension places and dismisses itself so it can stay open. A right-click or the Menu key
 * asks for the context menu.
 */
export const AllotIndicator = GObject.registerClass(
  class AllotIndicator extends PanelMenu.Button {
    /**
     * @param {Gio.File} iconDirectory
     * @param {(byKeyboard: boolean) => void} onActivate
     * @param {() => void} onContextMenu
     */
    constructor(iconDirectory, onActivate, onContextMenu) {
      super(0.5, APP_NAME, true);
      this._iconDirectory = iconDirectory;
      this._onActivate = onActivate;
      this._onContextMenu = onContextMenu;
      this._icon = new St.Icon({ style_class: "system-status-icon" });
      this.add_child(this._icon);
    }

    /** @param {IndicatorStatus} status */
    showStatus(status) {
      this._icon.gicon = new Gio.FileIcon({
        file: this._iconDirectory.get_child(iconFile(status.icon)),
      });
      this.accessible_name = accessibleName(status);
    }

    /** @returns {Gio.Icon} The icon showing now, which notifications use as their logo. */
    get currentIcon() {
      return this._icon.gicon;
    }

    /** @param {boolean} open */
    setOpen(open) {
      if (open) {
        this.add_style_pseudo_class("checked");
      } else {
        this.remove_style_pseudo_class("checked");
      }
    }

    vfunc_event(event) {
      const type = event.type();
      const isPress = type === Clutter.EventType.BUTTON_PRESS;
      if (isPress && event.get_button() === Clutter.BUTTON_SECONDARY) {
        this._onContextMenu();
        return Clutter.EVENT_STOP;
      }
      if (isPress || type === Clutter.EventType.TOUCH_BEGIN) {
        this._onActivate(false);
        return Clutter.EVENT_STOP;
      }
      // Here rather than in the key press handler, which the context menu gets ahead of: the
      // shell's PopupMenu toggles on Enter and Space on its source.
      const isKey = type === Clutter.EventType.KEY_PRESS;
      if (isKey && ACTIVATING_KEYS.includes(event.get_key_symbol())) {
        this._onActivate(true);
        return Clutter.EVENT_STOP;
      }
      return Clutter.EVENT_PROPAGATE;
    }

    vfunc_key_press_event(event) {
      if (event.get_key_symbol() === Clutter.KEY_Menu) {
        this._onContextMenu();
        return Clutter.EVENT_STOP;
      }
      return super.vfunc_key_press_event(event);
    }
  },
);
