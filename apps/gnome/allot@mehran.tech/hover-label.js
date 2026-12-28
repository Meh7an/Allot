import Clutter from "gi://Clutter";
import GLib from "gi://GLib";
import Pango from "gi://Pango";
import St from "gi://St";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

const HOVER_DELAY_MS = 300;
const HOVER_GAP_PX = 4;
const MAX_TEXT_WIDTH_PX = 480;

/**
 * The shell has no tooltips, so rows show their detail in one small label that floats under the
 * hovered row. A row carries its text in `allotHover`, read when the label shows; a row without
 * text shows none. A row that a press acts on also carries `allotHoverAction`, a function that says
 * what the press does, for a second line, or gives nothing while the press does nothing.
 */
export class HoverLabel {
  #label;
  #text;
  #action;
  /** @type {St.Widget | null} */
  #row = null;
  #timer = 0;

  constructor() {
    this.#label = new St.BoxLayout({
      style_class: "allot-hover-label",
      orientation: Clutter.Orientation.VERTICAL,
      visible: false,
    });
    this.#text = new St.Label();
    this.#text.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
    this.#text.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
    this.#action = new St.Label({ style_class: "allot-hover-action" });
    this.#label.add_child(this.#text);
    this.#label.add_child(this.#action);
    Main.uiGroup.add_child(this.#label);
  }

  /**
   * @template {St.Widget} Row
   * @param {Row} row
   * @returns {Row}
   */
  attach(row) {
    row.reactive = true;
    row.track_hover = true;
    row.connect("notify::hover", () => {
      if (row.hover) {
        this.#schedule(row);
      } else if (this.#row === row) {
        this.hide();
      }
    });
    row.connect("destroy", () => {
      if (this.#row === row) {
        this.hide();
      }
    });
    return row;
  }

  hide() {
    this.#clearTimer();
    this.#row = null;
    this.#label.hide();
  }

  destroy() {
    this.#clearTimer();
    this.#row = null;
    this.#label.destroy();
  }

  /** @param {St.Widget} row */
  #schedule(row) {
    this.#clearTimer();
    this.#label.hide();
    this.#row = row;
    this.#timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, HOVER_DELAY_MS, () => {
      this.#timer = 0;
      this.#show(row);
      return GLib.SOURCE_REMOVE;
    });
  }

  /** @param {St.Widget} row */
  #show(row) {
    const text = row.allotHover ?? "";
    if (text === "") {
      return;
    }
    const action = row.allotHoverAction === undefined ? "" : row.allotHoverAction();
    const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
    this.#text.text = text;
    this.#text.style_class = row.allotHoverClass ?? "";
    this.#action.text = action;
    this.#action.visible = action !== "";
    this.#label.show();
    // Only a text too long for one line wraps, so a short one keeps its own width.
    this.#text.width = -1;
    this.#text.clutter_text.line_wrap = false;
    const [, textWidth] = this.#text.get_preferred_width(-1);
    if (textWidth > MAX_TEXT_WIDTH_PX * scale) {
      this.#text.clutter_text.line_wrap = true;
      this.#text.width = MAX_TEXT_WIDTH_PX * scale;
    }
    Main.uiGroup.set_child_above_sibling(this.#label, null);
    const [x, y] = row.get_transformed_position();
    const [width, height] = row.get_transformed_size();
    const [, labelWidth] = this.#label.get_preferred_width(-1);
    const [, labelHeight] = this.#label.get_preferred_height(labelWidth);
    const below = y + height + HOVER_GAP_PX * scale;
    const monitor = Main.layoutManager.findMonitorForActor(row);
    const fits = monitor === null || below + labelHeight <= monitor.y + monitor.height;
    // A label wider than the popup would run off the screen's edge next to it.
    const centered = x + (width - labelWidth) / 2;
    const left =
      monitor === null
        ? centered
        : Math.max(monitor.x, Math.min(centered, monitor.x + monitor.width - labelWidth));
    this.#label.set_position(
      Math.round(left),
      Math.round(fits ? below : y - labelHeight - HOVER_GAP_PX * scale),
    );
  }

  #clearTimer() {
    if (this.#timer !== 0) {
      GLib.source_remove(this.#timer);
      this.#timer = 0;
    }
  }
}
