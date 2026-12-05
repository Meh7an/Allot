import GLib from "gi://GLib";
import St from "gi://St";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

const HOVER_DELAY_MS = 300;
const HOVER_GAP_PX = 4;

/**
 * The shell has no tooltips, so rows show their detail in one small label that floats under the
 * hovered row. A row carries its text in `allotHover`, read when the label shows.
 */
export class HoverLabel {
  #label;
  /** @type {St.Widget | null} */
  #row = null;
  #timer = 0;

  constructor() {
    this.#label = new St.Label({ style_class: "allot-hover-label", visible: false });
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
    this.#label.text = row.allotHover ?? "";
    this.#label.show();
    Main.uiGroup.set_child_above_sibling(this.#label, null);
    const [x, y] = row.get_transformed_position();
    const [width, height] = row.get_transformed_size();
    const [, labelWidth] = this.#label.get_preferred_width(-1);
    const [, labelHeight] = this.#label.get_preferred_height(labelWidth);
    const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
    const below = y + height + HOVER_GAP_PX * scale;
    const monitor = Main.layoutManager.findMonitorForActor(row);
    const fits = monitor === null || below + labelHeight <= monitor.y + monitor.height;
    this.#label.set_position(
      Math.round(x + (width - labelWidth) / 2),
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
