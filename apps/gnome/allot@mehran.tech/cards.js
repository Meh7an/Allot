import Atk from "gi://Atk";
import Clutter from "gi://Clutter";
import GLib from "gi://GLib";
import Pango from "gi://Pango";
import St from "gi://St";

import { BarShare } from "./bar-share.js";
import { cardDescription, detailText } from "./lib/accessible-text.js";
import { QUIET_TICKS } from "./lib/benchmark-status.js";
import { AUTO_CHIP, AUTO_NAME, AUTO_TOOLTIP } from "./lib/job-card.js";
import { OPEN_FOLDER, openFolderDescription, showText } from "./lib/job-links.js";
import { bannerButtonText } from "./lib/service-banner.js";
import { DO_NOT_DISTURB_TEXT, WELCOME_BODY, WELCOME_TITLE } from "./lib/snapshot.js";

/** @import { ResizeAnswer } from "./contract.g.mjs" */
/** @import { AnswerButton, AnswerStrip, JobCard } from "./lib/job-card.js" */
/** @import { ServiceBanner } from "./lib/service-banner.js" */
/** @import { UpdateView } from "./lib/update-view.js" */
/** @import { JobLinks } from "./lib/job-links.js" */
/** @import { HoverLabel } from "./hover-label.js" */
/** @import { JobGroup, JobRow, RecentLine, UnleasedLine, WelcomeCard } from "./lib/snapshot.js" */

const GROUP_ICONS = {
  benchmark: "alarm-symbolic",
  running: "media-playback-start-symbolic",
  waiting: "appointment-soon-symbolic",
};
const FADE_MS = 240;
const BAR_MS = 900;
const STEP_RUN_MS = 700;
const ENDED_OPACITY = 128;
const DASH_PX = 6;
const WARNING_ICON = "dialog-warning-symbolic";

/**
 * Turns a card's action press into a model call: Kill and Kill? press Kill, Remove presses
 * Remove, and More, Keep and Pin answer allotd's resize.
 *
 * @typedef {object} CardActions
 * @property {(lease: number) => void} kill
 * @property {(lease: number) => void} remove
 * @property {(lease: number, answer: ResizeAnswer) => void} answer
 * @property {(lease: number) => void} cancel
 *   Focus left a Kill? confirm.
 * @property {(actor: Clutter.Actor) => void} focused
 *   The keyboard reached this card, which may be scrolled out of sight.
 * @property {(lease: number) => void} show
 *   Brings the job's app forward.
 * @property {(lease: number) => void} openFolder
 * @property {(row: JobRow, source: Clutter.Actor | null) => void} menu
 *   Opens the card's menu at a control, or at the pointer without one.
 * @property {(lease: number) => string | null} appName
 * @property {(exe: string | null) => import("gi://Gio").Icon | null} appIcon
 * @property {import("gi://Gio").Icon} resizeIcon
 */

/**
 * How opaque a dimmed part stays: dimming says nothing in high contrast, where the word beside it
 * does the work and the text must keep its full contrast.
 *
 * @param {number} dimmed
 * @returns {number}
 */
export function dimmedOpacity(dimmed) {
  return St.Settings.get().high_contrast ? 255 : dimmed;
}

/**
 * @param {string} styleClass
 * @param {string} [text]
 * @returns {St.Label}
 */
export function label(styleClass, text = "") {
  const result = new St.Label({
    style_class: styleClass,
    text,
    y_align: Clutter.ActorAlign.CENTER,
  });
  result.clutter_text.ellipsize = Pango.EllipsizeMode.END;
  return result;
}

export class GroupHeading {
  actor;
  #label;

  /** @param {JobGroup} group */
  constructor(group) {
    this.actor = new St.BoxLayout({
      style_class: `allot-group-heading allot-group-${group.kind}`,
    });
    this.actor.add_child(
      new St.Icon({ style_class: "allot-group-icon", icon_name: GROUP_ICONS[group.kind] }),
    );
    this.#label = label("allot-group-label", group.heading);
    this.actor.add_child(this.#label);
  }

  destroy() {
    this.actor.destroy();
    this.actor = null;
  }

  /** @param {JobGroup} group */
  update(group) {
    this.#label.text = group.heading;
  }
}

/** The `No lease · N  ids  usage` line; its hover label lists each session's load. */
export class UnleasedLineView {
  actor;
  #label;

  /** @param {HoverLabel} hover */
  constructor(hover) {
    this.actor = hover.attach(
      new St.BoxLayout({ style_class: "allot-unleased-line", x_expand: true }),
    );
    this.actor.add_child(
      new St.Icon({
        style_class: "allot-unleased-icon",
        icon_name: WARNING_ICON,
        y_align: Clutter.ActorAlign.CENTER,
      }),
    );
    this.#label = label("allot-unleased-label");
    this.#label.x_expand = true;
    this.actor.add_child(this.#label);
  }

  destroy() {
    this.actor.destroy();
    this.actor = null;
  }

  /** @param {UnleasedLine} line */
  update(line) {
    this.#label.text = [line.label, line.ids, line.usage]
      .filter((part) => part !== "")
      .join("  ");
    this.actor.allotHover = line.details.join("\n");
    this.actor.accessible_name = `${line.label}: ${line.details.join("; ")}`;
  }
}

/**
 * A text of a job card that a press can act on. It is a button only while it is a link: as plain
 * text it has no tint, no focus and no press, but keeps its hover label.
 */
class CardLink {
  actor;
  #label;
  #describe;
  /** @type {keyof JobLinks} */
  #kind;
  /** @type {JobRow | null} */
  #row = null;

  /**
   * @param {object} options
   * @param {keyof JobLinks} options.kind
   * @param {string} options.textClass
   * @param {HoverLabel} options.hover
   * @param {(row: JobRow) => void} options.onPress
   * @param {(row: JobRow, source: Clutter.Actor) => void} options.onMenu
   * @param {() => void} options.onFocus
   * @param {(row: JobRow) => string} options.action What a press does, for the hover label.
   * @param {(row: JobRow) => string} options.describe The same for a screen reader.
   */
  constructor(options) {
    this.#kind = options.kind;
    this.#describe = options.describe;
    this.#label = label(options.textClass);
    this.actor = options.hover.attach(
      new St.Button({
        style_class: `allot-card-text allot-card-text-${options.kind}`,
        child: this.#label,
        x_expand: true,
        x_align: Clutter.ActorAlign.START,
        y_align: Clutter.ActorAlign.CENTER,
      }),
    );
    this.actor.connect("clicked", () => {
      if (this.#row !== null && this.#isLink) {
        // The hover label lies over the detail line, where a failure shows its note.
        options.hover.hide();
        options.onPress(this.#row);
      }
    });
    this.actor.connect("popup-menu", () => {
      if (this.#row !== null) {
        options.onMenu(this.#row, this.actor);
      }
    });
    this.actor.connect("key-focus-in", () => {
      this.#describeAction();
      options.onFocus();
    });
    this.actor.allotHoverClass = options.textClass;
    this.actor.allotHoverAction = () =>
      this.#row !== null && this.#isLink ? options.action(this.#row) : "";
  }

  /**
   * @param {JobRow} row
   * @param {object} shown
   * @param {string} shown.markup
   * @param {string} shown.name
   * @param {string} shown.hover The full text, which the card may shorten.
   */
  update(row, shown) {
    this.#row = row;
    const isLink = this.#isLink;
    this.#label.clutter_text.set_markup(shown.markup);
    this.actor.accessible_name = shown.name;
    this.actor.allotHover = shown.hover;
    this.actor.can_focus = isLink;
    this.actor.accessible_role = isLink ? Atk.Role.PUSH_BUTTON : Atk.Role.LABEL;
    setClass(this.actor, "allot-link", isLink);
    // A shell whose actors have no cursor of their own keeps the arrow.
    if (Clutter.CursorType !== undefined) {
      this.actor.set_cursor_type(
        isLink ? Clutter.CursorType.POINTER : Clutter.CursorType.DEFAULT,
      );
    }
  }

  /** @returns {boolean} */
  get #isLink() {
    return this.#row?.links[this.#kind] ?? false;
  }

  // Only when focus arrives, as for the card's action.
  #describeAction() {
    if (this.#row !== null) {
      this.actor.get_accessible()?.set_description(this.#describe(this.#row));
    }
  }
}

export class JobCardView {
  #actions;
  /** @type {JobRow | null} */
  #row = null;

  actor;
  #strip;
  #shortId;
  #project;
  #usage;
  #gapIcon;
  #tile;
  #tileLabel;
  #tileIcon;
  #command;
  #chip;
  #chipIcon;
  #chipLabel;
  #autoChip;
  #action;
  #detailIcon;
  #detail;
  #time;
  #answers;
  /** @type {Record<keyof AnswerStrip, St.Button>} */
  #answerButtons;
  #stepper;
  #bar;

  /**
   * @param {CardActions} actions
   * @param {HoverLabel} hover Shows why the session's measurement may be incomplete, the detail
   *   line in full, and what an answer does.
   */
  constructor(actions, hover) {
    this.#actions = actions;
    this.actor = new St.BoxLayout({
      style_class: "allot-card",
      orientation: Clutter.Orientation.VERTICAL,
      x_expand: true,
      reactive: true,
    });
    this.actor.connect("button-press-event", (_actor, event) => {
      if (event.get_button() !== Clutter.BUTTON_SECONDARY || this.#row === null) {
        return Clutter.EVENT_PROPAGATE;
      }
      actions.menu(this.#row, null);
      return Clutter.EVENT_STOP;
    });

    const linkOptions = {
      hover,
      onMenu: actions.menu,
      onFocus: () => actions.focused(this.actor),
    };
    this.#shortId = label("allot-strip-id");
    this.#project = new CardLink({
      ...linkOptions,
      kind: "folder",
      textClass: "allot-strip-project",
      onPress: (row) => actions.openFolder(row.id),
      action: () => OPEN_FOLDER,
      describe: (row) => openFolderDescription(row.session.projectPath, GLib.get_home_dir()),
    });
    this.#usage = label("allot-strip-usage");
    this.#gapIcon = hover.attach(
      new St.Icon({
        style_class: "allot-strip-gap",
        icon_name: WARNING_ICON,
        y_align: Clutter.ActorAlign.CENTER,
        visible: false,
      }),
    );
    this.#strip = new St.BoxLayout({ style_class: "allot-strip" });
    for (const child of [this.#shortId, this.#project.actor, this.#usage, this.#gapIcon]) {
      this.#strip.add_child(child);
    }

    this.#tileLabel = new St.Label({ style_class: "allot-tile-label" });
    this.#tileIcon = new St.Icon({ style_class: "allot-tile-icon", visible: false });
    const tileBox = new St.Widget({ layout_manager: new Clutter.BinLayout() });
    tileBox.add_child(this.#tileLabel);
    tileBox.add_child(this.#tileIcon);
    this.#tile = new St.Bin({
      style_class: "allot-tile",
      child: tileBox,
      y_align: Clutter.ActorAlign.CENTER,
    });
    this.#tileLabel.x_align = Clutter.ActorAlign.CENTER;
    this.#tileLabel.y_align = Clutter.ActorAlign.CENTER;
    this.#tileIcon.x_align = Clutter.ActorAlign.CENTER;
    this.#tileIcon.y_align = Clutter.ActorAlign.CENTER;

    this.#command = new CardLink({
      ...linkOptions,
      kind: "command",
      textClass: "allot-command",
      onPress: (row) => actions.show(row.id),
      action: (row) => showText(actions.appName(row.id)),
      describe: (row) => showText(actions.appName(row.id)),
    });

    this.#chipIcon = new St.Icon({ style_class: "allot-chip-icon", icon_name: "alarm-symbolic" });
    this.#chipLabel = new St.Label({
      style_class: "allot-chip-label",
      y_align: Clutter.ActorAlign.CENTER,
    });
    this.#chip = new St.BoxLayout({
      style_class: "allot-chip",
      y_align: Clutter.ActorAlign.CENTER,
    });
    this.#chip.add_child(this.#chipIcon);
    this.#chip.add_child(this.#chipLabel);

    // The Auto chip of an automatic lease, in the class chip's own style, with its tooltip.
    this.#autoChip = hover.attach(
      new St.BoxLayout({
        style_class: "allot-chip allot-chip-auto",
        y_align: Clutter.ActorAlign.CENTER,
        accessible_name: AUTO_NAME,
        visible: false,
      }),
    );
    this.#autoChip.allotHover = AUTO_TOOLTIP;
    this.#autoChip.add_child(
      new St.Label({
        style_class: "allot-chip-label",
        text: AUTO_CHIP,
        y_align: Clutter.ActorAlign.CENTER,
      }),
    );

    this.#action = new St.Button({
      style_class: "allot-action",
      can_focus: true,
      y_align: Clutter.ActorAlign.CENTER,
    });
    this.#action.connect("clicked", () => this.#pressed());
    this.#action.connect("popup-menu", () => {
      if (this.#row !== null) {
        actions.menu(this.#row, this.#action);
      }
    });
    this.#action.connect("key-focus-in", () => {
      this.#describeAction();
      this.#actions.focused(this.actor);
    });
    this.#action.connect("key-focus-out", () => {
      if (this.#row?.card.action === "confirm") {
        this.#actions.cancel(this.#row.id);
      }
    });

    const top = new St.BoxLayout({ style_class: "allot-row-top" });
    for (const child of [
      this.#tile,
      this.#command.actor,
      this.#chip,
      this.#autoChip,
      this.#action,
    ]) {
      top.add_child(child);
    }

    this.#detailIcon = new St.Icon({ style_class: "allot-detail-icon", visible: false });
    this.#detail = hover.attach(new St.Label({ style_class: "allot-detail", x_expand: true }));
    // Not a label to a screen reader: Orca reads out every change to a label in the popup.
    this.#time = new St.Label({
      style_class: "allot-time",
      accessible_role: Atk.Role.STATIC,
    });
    const detailLine = new St.BoxLayout({ style_class: "allot-detail-line" });
    for (const child of [this.#detailIcon, this.#detail, this.#time]) {
      detailLine.add_child(child);
    }

    this.#answerButtons = {
      more: this.#answerButton(hover, "more"),
      keep: this.#answerButton(hover, "keep"),
      pin: this.#answerButton(hover, "pin"),
    };
    this.#answers = new St.BoxLayout({ style_class: "allot-answers", visible: false });
    for (const button of Object.values(this.#answerButtons)) {
      this.#answers.add_child(button);
    }

    this.#stepper = new Stepper();

    const row = new St.BoxLayout({
      style_class: "allot-row",
      orientation: Clutter.Orientation.VERTICAL,
    });
    row.add_child(top);
    row.add_child(detailLine);
    row.add_child(this.#answers);
    row.add_child(this.#stepper.actor);

    this.#bar = new EdgeBar();

    this.actor.add_child(this.#strip);
    this.actor.add_child(row);
    this.actor.add_child(this.#bar.actor);
  }

  destroy() {
    this.#stepper.destroy();
    this.#bar.destroy();
    this.actor.destroy();
    this.actor = null;
  }

  /** @returns {St.Button} */
  get actionButton() {
    return this.#action;
  }

  /**
   * @param {JobRow} row
   * @param {boolean} animate
   */
  update(row, animate) {
    const before = this.#row;
    this.#row = row;
    const { card, session } = row;

    this.#shortId.text = session.shortId;
    this.#project.update(row, {
      markup: escape(session.project),
      name: session.project,
      hover: session.projectPath,
    });
    this.#usage.text = session.usage;
    this.#usage.visible = session.usage !== "";
    this.#gapIcon.visible = session.gaps !== "";
    this.#gapIcon.accessible_name = session.gaps;
    this.#gapIcon.allotHover = session.gaps;

    this.#showTile(card);
    this.#command.update(row, {
      markup: card.isStruck ? `<s>${escape(row.command)}</s>` : escape(row.command),
      name: row.command,
      hover: row.command,
    });
    this.#chipLabel.text = card.chip;
    this.#chipIcon.visible = card.isBenchmark;
    setClass(this.#chip, "allot-chip-benchmark", card.isBenchmark);
    this.#autoChip.visible = card.isAutomatic;
    for (const actor of [this.#tile, this.#command.actor, this.#chip, this.#autoChip]) {
      actor.opacity = card.isEnded ? dimmedOpacity(ENDED_OPACITY) : 255;
    }

    this.#showAction(card, before?.card.action ?? "none");
    this.#showDetail(card, row.note);
    this.#showAnswers(card.answers);
    this.#stepper.update(card.steps, animate);
    this.#bar.update(card, animate && before !== null);
  }

  /** @param {JobCard} card */
  #showTile(card) {
    const icon = card.isQueued ? null : this.#actions.appIcon(card.exePath);
    setClass(this.#tile, "allot-tile-queued", card.isQueued);
    this.#tileIcon.visible = icon !== null;
    this.#tileLabel.visible = icon === null;
    if (icon !== null) {
      this.#tileIcon.gicon = icon;
    }
    this.#tileLabel.text = card.tile;
  }

  /**
   * @param {JobCard} card
   * @param {JobCard["action"]} previous
   */
  #showAction(card, previous) {
    const button = this.#action;
    for (const kind of ["kill", "confirm", "remove", "none"]) {
      setClass(button, `allot-action-${kind}`, card.action === kind);
    }
    button.accessible_name = card.actionName;
    button.reactive = card.action !== "none";
    button.can_focus = card.action !== "none";
    if (card.action === previous && button.get_child() !== null) {
      return;
    }
    if (button.has_key_focus()) {
      this.#describeAction();
    }
    switch (card.action) {
      case "kill":
        button.child = new St.Icon({ icon_name: "process-stop-symbolic" });
        break;
      case "confirm": {
        const box = new St.BoxLayout({ style_class: "allot-confirm" });
        box.add_child(new St.Icon({ icon_name: "process-stop-symbolic" }));
        box.add_child(new St.Label({ text: "Kill?", y_align: Clutter.ActorAlign.CENTER }));
        button.child = box;
        // The handoff moves focus to the confirm, so Enter or Space can give the second press.
        if (previous !== "confirm") {
          button.grab_key_focus();
        }
        break;
      }
      case "remove":
        button.child = new St.Label({ text: "Remove", y_align: Clutter.ActorAlign.CENTER });
        break;
      case "none":
        button.child = new St.Widget();
        break;
    }
  }

  /**
   * @param {HoverLabel} hover
   * @param {ResizeAnswer} answer
   * @returns {St.Button}
   */
  #answerButton(hover, answer) {
    const button = hover.attach(
      new St.Button({ style_class: "allot-answer", can_focus: true, visible: false }),
    );
    button.connect("clicked", () => {
      if (this.#row !== null) {
        this.#actions.answer(this.#row.id, answer);
      }
    });
    button.connect("key-focus-in", () => this.#actions.focused(this.actor));
    return button;
  }

  /** @param {AnswerStrip | null} strip */
  #showAnswers(strip) {
    this.#answers.visible = strip !== null;
    /** @type {[St.Button, AnswerButton | null][]} */
    const shown = [
      [this.#answerButtons.more, strip?.more ?? null],
      [this.#answerButtons.keep, strip?.keep ?? null],
      [this.#answerButtons.pin, strip?.pin ?? null],
    ];
    for (const [button, answer] of shown) {
      button.visible = answer !== null;
      button.reactive = answer !== null;
      button.can_focus = answer !== null;
      if (answer !== null) {
        button.label = answer.label;
        button.accessible_name = answer.name;
        button.allotHover = answer.tooltip;
      }
    }
  }

  /**
   * @param {JobCard} card
   * @param {string} note A failed link's note, which takes the line's place; empty for none.
   */
  #showDetail(card, note) {
    const icon = note === "" ? card.icon : "warning";
    const icons = {
      timer: "alarm-symbolic",
      check: "object-select-symbolic",
      warning: WARNING_ICON,
    };
    this.#detailIcon.visible = icon !== "none";
    if (icon === "resize") {
      this.#detailIcon.gicon = this.#actions.resizeIcon;
    } else if (icon !== "none") {
      this.#detailIcon.icon_name = icons[icon];
    }
    for (const kind of ["check", "resize", "warning"]) {
      setClass(this.#detailIcon, `allot-detail-icon-${kind}`, icon === kind);
    }
    const strong = card.strong === "" ? "" : `<b>${escape(card.strong)}</b>`;
    this.#detail.clutter_text.set_markup(
      note === "" ? strong + escape(card.detail) : escape(note),
    );
    this.#detail.allotHover = note === "" ? card.detailTooltip : "";
    // A line with an icon, a benchmark status, a resize or a note, wraps instead of truncating.
    const wraps = icon !== "none";
    this.#detail.clutter_text.line_wrap = wraps;
    this.#detail.clutter_text.ellipsize = wraps
      ? Pango.EllipsizeMode.NONE
      : Pango.EllipsizeMode.END;
    if (this.#row !== null) {
      this.#detail.accessible_name = note === "" ? detailText(this.#row) : note;
    }
    setClass(this.#detail, "allot-danger", note === "" && card.detailIsDanger);
    this.#time.text = card.time;
    this.#time.visible = note === "" && card.time !== "";
    setClass(this.#time, "allot-warning", card.timeIsWarning);
  }

  // Only when focus arrives or the action changes: the text holds the ticking time, and Orca
  // reads out every change to the focused control's description.
  #describeAction() {
    if (this.#row !== null) {
      this.#action.get_accessible()?.set_description(cardDescription(this.#row));
    }
  }

  #pressed() {
    const row = this.#row;
    if (row === null) {
      return;
    }
    switch (row.card.action) {
      case "kill":
      case "confirm":
        this.#actions.kill(row.id);
        break;
      case "remove":
        this.#actions.remove(row.id);
        break;
      case "none":
        break;
    }
  }
}

/**
 * The 2 px bar along a card's bottom. St does not clip children to a parent's rounded corners, so
 * the track and the fill are drawn together, cut to the card's bottom curve.
 */
class EdgeBar {
  actor;
  #repaintId;
  #share;
  /** @type {string | null} */
  #tone = null;
  #isDashed = false;

  constructor() {
    this.actor = new St.DrawingArea({ style_class: "allot-bar", x_expand: true });
    this.#repaintId = this.actor.connect("repaint", () => this.#paint());
    this.#share = new BarShare(this.actor);
  }

  destroy() {
    this.actor.disconnect(this.#repaintId);
    this.actor.destroy();
    this.actor = null;
  }

  /**
   * @param {JobCard} card
   * @param {boolean} animate
   */
  update(card, animate) {
    this.actor.visible = card.barTone !== "none";
    if (card.barTone !== this.#tone) {
      this.#tone = card.barTone;
      for (const tone of ["running", "over", "waiting", "waiting-dashed", "frozen"]) {
        setClass(this.actor, `allot-bar-${tone}`, card.barTone === tone);
      }
      this.#isDashed = card.barTone === "waiting-dashed";
      this.actor.queue_repaint();
    }
    this.#share.moveTo(
      this.#isDashed ? 1 : card.barFraction,
      animate && card.barTone !== "frozen"
        ? { duration: BAR_MS, mode: Clutter.AnimationMode.LINEAR }
        : null,
    );
  }

  #paint() {
    const context = this.actor.get_context();
    const [width, height] = this.actor.get_surface_size();
    const node = this.actor.get_theme_node();
    const radius = node.get_length("-allot-bar-radius");

    // The card's inner bottom edge; its corners reach above this strip.
    context.moveTo(0, -radius);
    context.lineTo(width, -radius);
    context.arc(width - radius, height - radius, radius, 0, Math.PI / 2);
    context.arc(radius, height - radius, radius, Math.PI / 2, Math.PI);
    context.closePath();
    context.clip();

    // While the shell swaps stylesheets on a light or dark change, the track has no colour.
    const [hasTrack, track] = node.lookup_color("-allot-track-color", false);
    if (hasTrack) {
      setSource(context, track);
      context.paint();
    }
    setSource(context, node.get_foreground_color());
    if (this.#isDashed) {
      const dash = DASH_PX * St.ThemeContext.get_for_stage(global.stage).scale_factor;
      for (let x = 0; x < width; x += dash * 2) {
        context.rectangle(x, 0, dash, height);
      }
    } else {
      context.rectangle(0, 0, width * this.#share.value, height);
    }
    context.fill();
    context.$dispose();
  }
}

class Stepper {
  actor;
  #segments;
  #ticks;
  #runFill;

  constructor() {
    this.actor = new St.BoxLayout({ style_class: "allot-stepper", visible: false });
    this.#ticks = [];
    const quietBar = new St.BoxLayout({ style_class: "allot-step-ticks" });
    for (let index = 0; index < QUIET_TICKS; index++) {
      const tick = new St.Widget({ style_class: "allot-step-bar allot-step-tick", x_expand: true });
      this.#ticks.push(tick);
      quietBar.add_child(tick);
    }
    this.#runFill = new St.Widget({ style_class: "allot-step-run-fill" });
    const runTrack = new St.Widget({ style_class: "allot-step-bar" });
    runTrack.add_child(this.#runFill);
    spanWidth(this.#runFill, runTrack);
    this.#segments = {
      drain: segment(
        "allot-step-drain",
        "Drain",
        new St.Widget({ style_class: "allot-step-bar allot-step-solid" }),
      ),
      quiet: segment("allot-step-quiet", "Quiet", quietBar),
      run: segment("allot-step-run", "Run", runTrack),
    };
    for (const part of Object.values(this.#segments)) {
      this.actor.add_child(part.box);
    }
  }

  destroy() {
    this.actor.destroy();
    this.actor = null;
    this.#segments = null;
    this.#ticks = [];
    this.#runFill = null;
  }

  /**
   * @param {JobCard["steps"]} steps
   * @param {boolean} animate
   */
  update(steps, animate) {
    this.actor.visible = steps !== null;
    if (steps === null) {
      return;
    }
    const order = ["drain", "quiet", "run", "done"];
    const current = order.indexOf(steps.current);
    for (const [name, part] of Object.entries(this.#segments)) {
      const index = order.indexOf(name);
      const state = index < current ? "past" : index === current ? "current" : "upcoming";
      for (const stateName of ["past", "current", "upcoming"]) {
        setClass(part.box, `allot-step-${stateName}`, state === stateName);
      }
    }
    this.#ticks.forEach((tick, index) => setClass(tick, "allot-step-on", index < steps.quietTicks));
    fillTo(this.#runFill, steps.runFraction, animate ? STEP_RUN_MS : 0);
  }
}

/**
 * @param {string} styleClass
 * @param {string} name
 * @param {St.Widget} bar
 * @returns {{ box: St.BoxLayout }}
 */
function segment(styleClass, name, bar) {
  const box = new St.BoxLayout({
    style_class: `allot-step ${styleClass}`,
    orientation: Clutter.Orientation.VERTICAL,
  });
  box.add_child(bar);
  box.add_child(new St.Label({ style_class: "allot-step-label", text: name }));
  return { box };
}

export class RecentView {
  actor;
  #card;

  constructor() {
    this.actor = new St.BoxLayout({
      style_class: "allot-recent-view",
      orientation: Clutter.Orientation.VERTICAL,
    });
    const heading = new St.BoxLayout({ style_class: "allot-group-heading allot-group-recent" });
    heading.add_child(
      new St.Icon({ style_class: "allot-group-icon", icon_name: "object-select-symbolic" }),
    );
    heading.add_child(label("allot-group-label", "Recently finished"));
    this.#card = new St.BoxLayout({
      style_class: "allot-card allot-recent",
      orientation: Clutter.Orientation.VERTICAL,
    });
    this.actor.add_child(heading);
    this.actor.add_child(this.#card);
  }

  destroy() {
    this.actor.destroy();
    this.actor = null;
  }

  /** @param {RecentLine[]} lines */
  update(lines) {
    this.#card.destroy_all_children();
    for (const line of lines) {
      const row = new St.BoxLayout({ style_class: "allot-recent-row" });
      const command = label("allot-command", line.command);
      command.x_expand = true;
      row.add_child(command);
      if (line.shortId !== "") {
        row.add_child(label("allot-recent-id", line.shortId));
      }
      row.add_child(label("allot-recent-meta", line.meta));
      if (line.stats === "") {
        this.#card.add_child(row);
        continue;
      }
      // A job with statistics reads as two lines: the run, then its job's median and max.
      row.add_style_class_name("allot-recent-row-stats");
      const both = new St.BoxLayout({
        style_class: "allot-recent-line",
        orientation: Clutter.Orientation.VERTICAL,
      });
      both.add_child(row);
      both.add_child(label("allot-recent-stats", line.stats));
      this.#card.add_child(both);
    }
  }
}

export class WelcomeView {
  actor;
  #doNotDisturb;

  /** @param {() => void} onDone */
  constructor(onDone) {
    this.actor = new St.BoxLayout({
      style_class: "allot-card allot-welcome",
      orientation: Clutter.Orientation.VERTICAL,
      x_expand: true,
    });
    this.actor.add_child(label("allot-welcome-title", WELCOME_TITLE));
    this.actor.add_child(wrapped("allot-welcome-body", WELCOME_BODY));
    this.#doNotDisturb = wrapped("allot-welcome-note", DO_NOT_DISTURB_TEXT);
    this.actor.add_child(this.#doNotDisturb);
    const done = new St.Button({
      style_class: "button allot-welcome-done",
      label: "Done",
      can_focus: true,
      x_align: Clutter.ActorAlign.END,
    });
    done.connect("clicked", () => onDone());
    this.actor.add_child(done);
  }

  destroy() {
    this.actor.destroy();
    this.actor = null;
  }

  /** @param {WelcomeCard} welcome */
  update(welcome) {
    this.#doNotDisturb.visible = welcome.doNotDisturb;
  }
}

/** The banner stays undimmed, so it lives above the list of last known cards. */
export class ServiceBannerView {
  actor;
  #text;
  #problem;
  #button;
  #caption;
  #banner;

  /** @param {() => void} onStart */
  constructor(onStart) {
    this.#text = wrapped("allot-banner-text", "");
    this.#problem = wrapped("allot-banner-problem", "");
    const lines = new St.BoxLayout({
      orientation: Clutter.Orientation.VERTICAL,
      x_expand: true,
      y_align: Clutter.ActorAlign.CENTER,
    });
    lines.add_child(this.#text);
    lines.add_child(this.#problem);
    this.#button = new St.Button({
      style_class: "button allot-banner-button",
      can_focus: true,
      y_align: Clutter.ActorAlign.CENTER,
    });
    this.#button.connect("clicked", () => onStart());
    this.#banner = new St.BoxLayout({ style_class: "allot-banner" });
    this.#banner.add_child(lines);
    this.#banner.add_child(this.#button);
    this.#caption = label("allot-banner-caption");
    this.actor = new St.BoxLayout({
      style_class: "allot-banner-view",
      orientation: Clutter.Orientation.VERTICAL,
      clip_to_allocation: true,
      visible: false,
    });
    this.actor.add_child(this.#banner);
    this.actor.add_child(this.#caption);
  }

  /**
   * @param {ServiceBanner | null} banner
   * @param {boolean} animate
   */
  update(banner, animate) {
    if (banner !== null) {
      this.#text.text = banner.text;
      this.#problem.text = banner.problem;
      this.#problem.visible = banner.problem !== "";
      this.#button.visible = banner.button !== "none";
      const pressable = banner.button === "start" || banner.button === "restart";
      this.#button.reactive = pressable;
      this.#button.can_focus = pressable;
      this.#button.label = bannerButtonText(banner.button);
      setClass(this.#button, "allot-banner-button-muted", banner.button === "starting");
      this.#caption.text = banner.caption;
      this.#caption.visible = banner.caption !== "";
    }
    reveal(this.actor, banner !== null, animate);
  }
}

/** It is quiet where the service banner is red, except for an update that did not finish. */
export class UpdateBannerView {
  actor;
  #banner;
  #title;
  #detail;
  #update;
  #check;
  #notes;

  /**
   * @param {object} presses
   * @param {() => void} presses.update
   * @param {() => void} presses.check
   */
  constructor(presses) {
    this.#title = wrapped("allot-banner-text", "");
    this.#detail = wrapped("allot-banner-problem", "");
    const lines = new St.BoxLayout({ orientation: Clutter.Orientation.VERTICAL });
    lines.add_child(this.#title);
    lines.add_child(this.#detail);
    this.#update = bannerButton(presses.update);
    this.#check = bannerButton(presses.check);
    const buttons = new St.BoxLayout({ style_class: "allot-update-buttons" });
    buttons.add_child(this.#update);
    buttons.add_child(this.#check);
    this.#banner = new St.BoxLayout({
      style_class: "allot-banner allot-update-banner",
      orientation: Clutter.Orientation.VERTICAL,
    });
    this.#banner.add_child(lines);
    this.#banner.add_child(buttons);
    this.#notes = wrapped("allot-banner-caption", "");
    this.actor = new St.BoxLayout({
      style_class: "allot-banner-view",
      orientation: Clutter.Orientation.VERTICAL,
      clip_to_allocation: true,
      visible: false,
    });
    this.actor.add_child(this.#banner);
    this.actor.add_child(this.#notes);
  }

  /**
   * @param {UpdateView} view
   * @param {boolean} animate
   */
  update(view, animate) {
    const show = view.banner || view.notes.length > 0;
    if (show) {
      this.#banner.visible = view.banner;
      this.#title.text = view.title;
      this.#detail.text = view.detail;
      this.#detail.visible = view.detail !== "";
      showButton(this.#update, view.updateText, view.canUpdate);
      showButton(this.#check, view.checkText, view.canCheck);
      setClass(this.#banner, "allot-update-banner", !view.failed);
      this.#notes.text = view.notes.join("\n");
      this.#notes.visible = view.notes.length > 0;
    }
    reveal(this.actor, show, animate);
  }
}

/**
 * @param {() => void} onPress
 * @returns {St.Button}
 */
function bannerButton(onPress) {
  const button = new St.Button({
    style_class: "button allot-banner-button",
    can_focus: true,
    y_align: Clutter.ActorAlign.CENTER,
  });
  button.connect("clicked", () => onPress());
  return button;
}

/**
 * Muted and out of the focus order while it cannot be pressed.
 *
 * @param {St.Button} button
 * @param {string} text
 * @param {boolean} canPress
 */
function showButton(button, text, canPress) {
  button.visible = text !== "";
  button.label = text;
  button.reactive = canPress;
  button.can_focus = canPress;
  setClass(button, "allot-banner-button-muted", !canPress);
}

/**
 * @param {Clutter.Actor} actor
 */
export function fadeIn(actor) {
  actor.opacity = 0;
  actor.ease({ opacity: 255, duration: FADE_MS, mode: Clutter.AnimationMode.EASE_OUT_QUAD });
}

/**
 * A row still easing out when the popup goes is destroyed with the popup, and its ease never
 * completes.
 *
 * @param {{ actor: Clutter.Actor, destroy: () => void }} view
 */
export function collapse(view) {
  const { actor } = view;
  actor.reactive = false;
  actor.set_height(actor.height);
  actor.ease({
    opacity: 0,
    height: 0,
    duration: FADE_MS,
    mode: Clutter.AnimationMode.EASE_OUT_QUAD,
    onComplete: () => view.destroy(),
  });
}

/**
 * The block clips its children, so they are cut rather than squeezed on the way.
 *
 * @param {St.Widget} actor
 * @param {boolean} show
 * @param {boolean} animate
 */
export function reveal(actor, show, animate) {
  if (actor.allotRevealed === show) {
    return;
  }
  actor.allotRevealed = show;
  actor.remove_all_transitions();
  if (!animate) {
    actor.visible = show;
    actor.opacity = 255;
    actor.height = -1;
    return;
  }
  const mode = Clutter.AnimationMode.EASE_OUT_QUAD;
  if (show) {
    actor.show();
    const width = actor.get_parent()?.width ?? -1;
    const [, natural] = actor.get_preferred_height(width);
    actor.opacity = 0;
    actor.height = 0;
    actor.ease({
      opacity: 255,
      height: natural,
      duration: FADE_MS,
      mode,
      onComplete: () => {
        actor.height = -1;
      },
    });
  } else {
    actor.set_height(actor.height);
    actor.ease({
      opacity: 0,
      height: 0,
      duration: FADE_MS,
      mode,
      onComplete: () => {
        actor.hide();
        actor.height = -1;
        actor.opacity = 255;
      },
    });
  }
}

/**
 * @param {string} styleClass
 * @param {string} text
 * @returns {St.Label}
 */
function wrapped(styleClass, text) {
  const result = new St.Label({ style_class: styleClass, text });
  result.clutter_text.line_wrap = true;
  result.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
  return result;
}

/**
 * The filled share is only the fill's horizontal scale, which eases without a relayout on every
 * tick.
 *
 * @param {Clutter.Actor} fill
 * @param {Clutter.Actor} track
 */
function spanWidth(fill, track) {
  fill.add_constraint(
    new Clutter.BindConstraint({ source: track, coordinate: Clutter.BindCoordinate.WIDTH }),
  );
  fill.set_pivot_point(0, 0.5);
  fill.scale_x = 0;
}

/**
 * @param {Clutter.Actor} fill
 * @param {number} fraction From 0 to 1.
 * @param {number} duration Milliseconds; 0 jumps there.
 */
function fillTo(fill, fraction, duration) {
  fill.remove_transition("scale-x");
  if (duration === 0) {
    fill.scale_x = fraction;
  } else {
    fill.ease({ scale_x: fraction, duration, mode: Clutter.AnimationMode.LINEAR });
  }
}

/**
 * @param {import("gi://cairo").Context} context
 * @param {import("gi://Cogl").Color} color
 */
export function setSource(context, color) {
  context.setSourceRGBA(color.red / 255, color.green / 255, color.blue / 255, color.alpha / 255);
}

/**
 * @param {St.Widget} actor
 * @param {string} name
 * @param {boolean} on
 */
export function setClass(actor, name, on) {
  if (on) {
    actor.add_style_class_name(name);
  } else {
    actor.remove_style_class_name(name);
  }
}

/**
 * @param {string} text
 * @returns {string}
 */
function escape(text) {
  return GLib.markup_escape_text(text, -1);
}
