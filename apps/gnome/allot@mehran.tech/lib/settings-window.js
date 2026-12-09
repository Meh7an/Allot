import { CancelledError } from "./results.js";
import { FitPreviews, NOT_YET_TEXT } from "./fit-previews.js";
import {
  benchmarksText,
  estimatesText,
  fitsCaption,
  fitsText,
  headroomText,
  historyText,
} from "./live-text.js";
import { START_TIMEOUT_MS } from "./poller.js";
import { resourcesView } from "./resources-view.js";
import { restartService } from "./service-launcher.js";
import { STOP_CONFIRM_TITLE, stopConfirmation } from "./service-menu.js";
import { serviceButtonText, serviceRow, sessionServiceStatus } from "./service-row.js";
import {
  NumberModel,
  PinListModel,
  RuleListModel,
  SizeTableModel,
  SwitchModel,
} from "./setting-values.js";
import { SERVICE_PAGE, restartNote, settingsBanners } from "./settings-banners.js";
import { SettingsAnnouncer, announcerView } from "./settings-announcer.js";
import { SettingsSession } from "./settings-session.js";
import {
  CONFIG_MISSING_TEXT,
  LOADING_TEXT,
  resetAllConfirmation,
  resetPageConfirmation,
  saveStatusText,
} from "./settings-text.js";
import { UpdateActions } from "./update-actions.js";
import { UPDATE_HOLD_MS, UPDATING_TEXT, isUpdating, updateView } from "./update-view.js";

/**
 * @import { PollResult } from "./results.js"
 * @import { DataPaths } from "./config.js"
 * @import { Timers } from "./poller.js"
 * @import { MeterToggles } from "./settings.js"
 * @import { RestartClient, RestartLauncher } from "./service-launcher.js"
 * @import { Reach } from "./service-row.js"
 * @import { BannerAction, SettingsBanner } from "./settings-banners.js"
 * @import { PageModel, SettingsClient } from "./settings-session.js"
 * @import { Confirmation } from "./settings-text.js"
 * @import { ValueModel } from "./setting-values.js"
 * @import { UiState } from "../contract.g.mjs"
 * @import { UpdateClient } from "./update-actions.js"
 * @import { UpdateView } from "./update-view.js"
 */

// The Settings window of the GNOME and KDE panels without its toolkit: the session with allotd,
// what each page shows, the live sentences, and the service's Start, Stop and Restart. Each panel
// builds its widgets from this and calls back into it.

/** allotd's pages in their order, with each panel's icon for them. */
export const ALLOTD_PAGES = [
  {
    id: "admission",
    label: "Admission",
    gnomeIcon: "preferences-system-symbolic",
    kdeIcon: "view-statistics",
  },
  { id: "sizes", label: "Sizes", gnomeIcon: "view-grid-symbolic", kdeIcon: "view-list-details" },
  {
    id: "commands",
    label: "Commands",
    gnomeIcon: "utilities-terminal-symbolic",
    kdeIcon: "utilities-terminal",
  },
  { id: "benchmarks", label: "Benchmarks", gnomeIcon: "alarm-symbolic", kdeIcon: "chronometer" },
  {
    id: "leases",
    label: "Leases",
    gnomeIcon: "document-open-recent-symbolic",
    kdeIcon: "password-copy",
  },
  {
    id: "service",
    label: "Service",
    gnomeIcon: "network-server-symbolic",
    kdeIcon: "network-server",
  },
];

/** The pages whose sentences use allotd's fit preview, which runs only while one is shown. */
export const PAGES_WITH_FITS = ["admission", "sizes"];

export const WHAT_FITS_TITLE = "What Fits on This Machine";

export const TEST_COMMAND_TITLE = "Test a Command";

export const TEST_COMMAND_HELP =
  "Shows how the hook would treat this command with the rules below.";

export const TEST_RULE_HELP = "Shows how the hook would treat this command with this rule.";

const PORT_KEY = "daemon.port";
const START_POLL_MS = 500;
// How often the update card asks allotd while the window shows, and while an update is under way.
const UPDATE_POLL_MS = 5000;
const UPDATE_BUSY_POLL_MS = 1000;
const RESTARTING_TEXT = "Updating… the service restarts for a few seconds.";

/**
 * A part of an allotd page, in the order it shows.
 *
 * @typedef {(
 *   | { kind: "extra", id: "service_status" | "update_card" | "what_fits" | "files" }
 *   | { kind: "settings", title: string, settings: ValueModel<unknown>[], live: string | null }
 *   | { kind: "sizes", title: string, table: SizeTableModel }
 *   | { kind: "rules", title: string, rules: RuleListModel }
 *   | { kind: "pins", title: string, pins: PinListModel }
 *   | { kind: "reset", all: boolean }
 * )} PageSection
 */

/**
 * The parts of an allotd page: the spec's groups, rarely changed keys last under an Advanced
 * heading, the page's own groups where they go, then Reset.
 *
 * @param {PageModel} model
 * @returns {PageSection[]}
 */
export function pageSections(model) {
  const pageId = model.spec.id;
  /** @type {PageSection[]} */
  const sections = [];
  if (pageId === SERVICE_PAGE) {
    sections.push({ kind: "extra", id: "service_status" });
  }
  /** @type {PageSection[]} */
  const advanced = [];
  for (const group of model.groups) {
    // The pin list is a card of its own, after the group's other settings.
    const pins = group.settings.filter((setting) => setting instanceof PinListModel);
    const normal = group.settings.filter(
      (setting) => !setting.spec.advanced && !(setting instanceof PinListModel),
    );
    const rare = group.settings.filter((setting) => setting.spec.advanced);
    if (normal.length > 0) {
      const live = rare.length === 0 ? group.spec.id : null;
      sections.push(settingsSection(group.spec.label, normal, live));
    }
    if (rare.length > 0) {
      // The live sentence goes with the group's last part.
      advanced.push(settingsSection(`Advanced: ${group.spec.label}`, rare, group.spec.id));
    }
    for (const list of pins) {
      sections.push({ kind: "pins", title: list.label, pins: list });
    }
    if (pageId === "admission" && group.spec.id === "learn") {
      sections.push({ kind: "extra", id: "what_fits" });
    }
    if (pageId === SERVICE_PAGE && group.spec.id === "updates") {
      sections.push({ kind: "extra", id: "update_card" });
    }
  }
  if (pageId === SERVICE_PAGE) {
    sections.push({ kind: "extra", id: "files" });
  }
  sections.push(...advanced, { kind: "reset", all: pageId === SERVICE_PAGE });
  return sections;
}

/**
 * @param {string} title
 * @param {ValueModel<unknown>[]} settings
 * @param {string | null} live
 * @returns {PageSection}
 */
function settingsSection(title, settings, live) {
  const first = settings[0];
  if (first instanceof SizeTableModel) {
    return { kind: "sizes", title, table: first };
  }
  if (first instanceof RuleListModel) {
    return { kind: "rules", title, rules: first };
  }
  return { kind: "settings", title, settings, live };
}

/**
 * What an allotd page shows above its settings.
 *
 * @typedef {object} PageState
 * @property {SettingsBanner[]} banners
 * @property {string} status The save status, Loading settings…, or empty.
 * @property {boolean} readOnly
 */

/**
 * The Service page's status row.
 *
 * @typedef {object} ServiceRowView
 * @property {string} text
 * @property {string} button The button's title.
 * @property {boolean} canPress
 * @property {boolean} opensLogs Whether Open Logs shows beside it.
 */

/**
 * What Fits on This Machine: a row per class, then the caption.
 *
 * @typedef {object} WhatFitsView
 * @property {Array<{ label: string, text: string }>} rows
 * @property {string} caption
 */

/**
 * What the window model needs from the panel that shows it.
 *
 * @typedef {object} WindowHost
 * @property {(confirmation: Confirmation, onConfirm: () => void) => void} confirm Asks first;
 *   the primary button is destructive.
 * @property {(text: string) => void} notify A brief notice.
 * @property {(text: string) => void} [log] A line for the panel's log, for what the user need not
 *   see.
 * @property {(path: string) => void} openPath Opens a file or folder in its default app.
 * @property {(path: string) => boolean | Promise<boolean>} [exists] Whether a file exists; a
 *   host without it treats every file as there.
 * @property {() => number} now A monotonic clock in milliseconds.
 */

/**
 * @typedef {object} WindowOptions
 * @property {SettingsClient & RestartClient & UpdateClient & {
 *   poll: () => Promise<PollResult>,
 *   shutdown: (options?: { record: boolean }) => Promise<string | null>,
 * }} client
 * @property {Timers} timers
 * @property {RestartLauncher} launcher
 * @property {DataPaths} paths
 * @property {Reach} reach How the panel reaches allotd, which its texts name when it does not
 *   answer.
 * @property {(port: number) => void} [followPort] Called after a restart that moved allotd to a
 *   new port, for a panel that dials one.
 * @property {(value: number) => string} number Formats a number for the user's locale.
 * @property {() => Promise<string | null>} readStopRecord
 * @property {WindowHost} host
 * @property {() => Promise<string | null>} [stop] Stops the service, when the panel has its
 *   own way that its popup follows; `client.shutdown()` otherwise.
 * @property {() => Promise<string | null>} [start] Starts it likewise; `launcher.start()`
 *   otherwise.
 * @property {UpdateActions} [updates] The panel's own Update and Check Now, which its popup
 *   follows; the window makes its own without.
 * @property {string | null} [ownVersion] The panel's own version; without it the card shows no
 *   notes from `allot update`.
 * @property {(ms: number) => string} [timeOfDay] A time as the user's short time of day.
 */

/**
 * One Settings window's state: its session with allotd, the fit previews, and the service's
 * state as the window knows it. `onChange` fires whenever anything it shows may have changed.
 */
export class SettingsWindowModel {
  session;
  fits;
  number;
  paths;
  /** Whether a GPU shares system memory, so the VRAM meter reads "GPU memory". */
  sharesMemory = false;
  /** @type {(() => void) | null} */
  onChange = null;
  /**
   * Speaks a text to screen readers without moving focus: errors and outcomes.
   *
   * @type {((text: string) => void) | null}
   */
  onAnnounce = null;

  #client;
  #announcer = new SettingsAnnouncer();
  /** @type {string | null} */
  #shownPage = null;
  #timers;
  #launcher;
  #host;
  #stop;
  #start;
  #followPort;
  /** @type {Reach} */
  #reach;
  /** @type {string | null} */
  #version = null;
  #starting = false;
  #startedAt = 0;
  /** @type {unknown} */
  #startTimer = null;
  #disposed = false;
  #visible = false;
  #updates;
  #ownVersion;
  #timeOfDay;
  /**
   * The newest state allotd served, which the update card reads.
   *
   * @type {UiState | null}
   */
  #served = null;
  /** @type {number | null} */
  #missedSince = null;
  #restarting = false;
  /** @type {unknown} */
  #updateTimer = null;

  /** @param {WindowOptions} options */
  constructor(options) {
    this.#client = options.client;
    this.#timers = options.timers;
    this.#launcher = options.launcher;
    this.#host = options.host;
    this.#reach = options.reach;
    this.#followPort = options.followPort ?? null;
    this.#stop = options.stop ?? (() => options.client.shutdown());
    this.#start = options.start ?? (() => options.launcher.start());
    this.number = options.number;
    this.paths = options.paths;
    this.#ownVersion = options.ownVersion ?? null;
    this.#timeOfDay = options.timeOfDay ?? ((ms) => new Date(ms).toLocaleTimeString());
    this.#updates =
      options.updates ??
      new UpdateActions(
        options.client,
        () => void this.pollUpdate(),
        () => this.#host.now(),
        options.host.log,
      );
    this.#updates.listen(() => this.#changed());
    this.session = new SettingsSession(options.client, options.timers, {
      platform: "linux",
      readStopRecord: options.readStopRecord,
    });
    this.fits = new FitPreviews(this.session, options.timers);

    let previousStatus = this.session.status;
    this.session.onChange = () => {
      if (this.session.status !== previousStatus) {
        previousStatus = this.session.status;
        this.#statusChanged();
      }
      this.fits.sessionChanged();
      this.#changed();
    };
    this.fits.onChange = () => this.#changed();
  }

  /** @returns {Reach} */
  get reach() {
    return this.#reach;
  }

  /**
   * Fetches now and every 5 s while shown; hiding sends what is pending.
   *
   * @param {boolean} visible
   */
  setVisible(visible) {
    this.#visible = visible;
    this.session.setVisible(visible);
    this.#clearUpdateTimer();
    if (visible) {
      void this.#tickUpdate();
    }
  }

  /** Stops the timers; a change still pending was sent by `setVisible(false)`. */
  dispose() {
    this.#disposed = true;
    this.#clearUpdateTimer();
    this.session.onChange = null;
    this.fits.onChange = null;
    this.fits.dispose();
    this.session.dispose();
    if (this.#startTimer !== null) {
      this.#timers.clearTimeout(this.#startTimer);
      this.#startTimer = null;
    }
  }

  /**
   * The page now shown: fit previews run only while a page that shows them is open.
   *
   * @param {string} pageId
   */
  showPage(pageId) {
    this.fits.setActive(PAGES_WITH_FITS.includes(pageId));
    if (pageId !== this.#shownPage) {
      this.#shownPage = pageId;
      this.#announcer.pageShown();
      this.#announce();
    }
  }

  /** Fetches the settings again, such as when the window takes focus. */
  async refresh() {
    try {
      await this.session.refresh();
    } catch (error) {
      if (!(error instanceof CancelledError)) {
        throw error;
      }
    }
  }

  /**
   * Whether a GPU shares system memory, from one poll of allotd.
   *
   * @param {MeterToggles} meters
   */
  async readSharesMemory(meters) {
    try {
      const result = await this.#client.poll();
      if (result.state !== null) {
        this.sharesMemory = resourcesView("running", result.state, meters, false).sharesMemory;
        this.#changed();
      }
    } catch (error) {
      if (!(error instanceof CancelledError)) {
        throw error;
      }
    }
  }

  /**
   * @param {string} pageId
   * @returns {PageState}
   */
  pageState(pageId) {
    const session = this.session;
    const save = session.saveStatus;
    // While allotd does not answer, "All changes saved" would say more than is known.
    const quiet = session.status !== "ready" && save.kind === "saved";
    const status = session.status === "loading" ? LOADING_TEXT : quiet ? "" : saveStatusText(save);
    return {
      banners: this.#banners(pageId),
      status,
      readOnly: session.readOnly,
    };
  }

  /**
   * A group's live sentence, or `null` for a group without one.
   *
   * @param {string} pageId
   * @param {string} groupId
   * @returns {string | null}
   */
  live(pageId, groupId) {
    const number = this.number;
    /** @param {string} key */
    const value = (key) => {
      const model = this.session.setting(key);
      return model instanceof NumberModel ? (model.value ?? 0) : 0;
    };
    switch (`${pageId}/${groupId}`) {
      case "admission/keep_free":
        if (this.fits.unavailable !== null) {
          return this.fits.unavailable;
        }
        return this.fits.latest === null
          ? NOT_YET_TEXT
          : headroomText(this.fits.latest.kept_free, number);
      case "admission/learn": {
        const lower = this.session.setting("estimates.lower");
        return estimatesText(
          {
            lower: lower instanceof SwitchModel ? lower.value : true,
            minRuns: value("estimates.min_runs"),
            marginPct: value("estimates.margin_pct"),
          },
          number,
        );
      }
      case "benchmarks/quiet":
        return benchmarksText(
          {
            cpuPct: value("benchmark.quiet_cpu_pct"),
            gpuPct: value("benchmark.quiet_gpu_pct"),
            quietSecs: value("benchmark.quiet_secs"),
            maxWaitSecs: value("benchmark.max_quiet_wait_secs"),
          },
          number,
        );
      case "leases/history":
        return historyText(
          {
            leaseDays: value("retention.lease_days"),
            historyDays: value("retention.history_days"),
            keepRuns: value("retention.keep_runs_per_job"),
            maxRuns: value("retention.max_job_runs"),
          },
          number,
        );
      default:
        return null;
    }
  }

  /**
   * An extra line under a setting, such as Port's restart note.
   *
   * @param {string} key
   * @returns {string | null}
   */
  note(key) {
    return restartNote(this.session, key);
  }

  /** @returns {WhatFitsView} */
  get whatFits() {
    const preview = this.fits.unavailable === null ? this.fits.latest : null;
    const classes = this.session.setting("classes");
    const labels = classes instanceof SizeTableModel ? classes.rows : [];
    const rows = (preview?.classes ?? []).map((fit) => {
      const label = labels.find((view) => view.row.name === fit.name)?.label ?? fit.name;
      const now = fitsText(fit.now, fit.min_cores, this.number);
      const idle = fitsText(fit.idle, fit.min_cores, this.number);
      return { label, text: `Now: ${now} · When idle: ${idle}` };
    });
    const caption =
      this.fits.unavailable ??
      (preview === null ? NOT_YET_TEXT : fitsCaption(preview.cpu_busy_pct, this.number));
    return { rows, caption };
  }

  /** @returns {ServiceRowView | null} `null` before allotd first answered. */
  get serviceRow() {
    if (this.#restarting) {
      return { text: RESTARTING_TEXT, button: UPDATING_TEXT, canPress: false, opensLogs: false };
    }
    const status = sessionServiceStatus(this.session.status, this.#starting);
    if (status === null) {
      return null;
    }
    const shown = serviceRow(status, this.session.status, this.#version, this.#reach);
    return {
      text: shown.text,
      button: serviceButtonText(shown.button),
      canPress: shown.button !== "starting",
      opensLogs: shown.opensLogs,
    };
  }

  /**
   * What the Service page's update card says and offers.
   *
   * @returns {UpdateView}
   */
  get updateCard() {
    return updateView(
      this.#served === null ? "stopped" : "running",
      this.#served?.update ?? null,
      this.#updates.press,
      this.#ownVersion,
      { nowMs: Date.now(), timeOfDay: this.#timeOfDay },
    );
  }

  /** Update on the card. */
  pressUpdate() {
    void this.#updates.start();
  }

  /** Check Now on the card. */
  pressCheck() {
    void this.#updates.check();
  }

  /**
   * Asks allotd for its update status. While an update is under way allotd restarts, and not
   * answering for a while is that restart rather than a stopped service.
   *
   * @returns {Promise<void>} Rejects only with an error that is not a cancel.
   */
  async pollUpdate() {
    let polled;
    try {
      polled = await this.#client.poll();
    } catch (error) {
      if (error instanceof CancelledError) {
        return;
      }
      throw error;
    }
    if (this.#disposed) {
      return;
    }
    this.#takeUpdate(polled);
    this.#changed();
  }

  /** @param {PollResult} polled */
  #takeUpdate(polled) {
    if (polled.status === "running" && polled.state !== null) {
      this.#served = polled.state;
      this.#missedSince = null;
      this.#restarting = false;
      this.#updates.observe(polled.state.update);
      return;
    }
    const isGap =
      polled.status === "stopped" || polled.status === "off_bus" || polled.status === "starting";
    if (isGap && isUpdating(this.#served)) {
      const now = this.#host.now();
      const since = this.#missedSince ?? now;
      this.#missedSince = since;
      if (now - since < UPDATE_HOLD_MS) {
        this.#restarting = true;
        return;
      }
    }
    this.#served = null;
    this.#missedSince = null;
    this.#restarting = false;
  }

  async #tickUpdate() {
    this.#updateTimer = null;
    try {
      await this.pollUpdate();
    } catch (error) {
      this.#host.log?.(`Allot: cannot read the update status: ${error}`);
    }
    if (!this.#visible || this.#disposed || this.#updateTimer !== null) {
      return;
    }
    const busy =
      this.#restarting || isUpdating(this.#served) || this.#updates.press.pending !== "none";
    this.#updateTimer = this.#timers.setTimeout(
      () => void this.#tickUpdate(),
      busy ? UPDATE_BUSY_POLL_MS : UPDATE_POLL_MS,
    );
  }

  #clearUpdateTimer() {
    if (this.#updateTimer !== null) {
      this.#timers.clearTimeout(this.#updateTimer);
      this.#updateTimer = null;
    }
  }

  /**
   * The banners of a page. While an update restarts allotd they say nothing: the service is not
   * missing.
   *
   * @param {string} pageId
   * @returns {SettingsBanner[]}
   */
  #banners(pageId) {
    return this.#restarting ? [] : settingsBanners(this.session, pageId, this.#reach, this.number);
  }

  /**
   * The changed settings Reset Page would reset; none while they cannot be changed.
   *
   * @param {string} pageId
   * @returns {ValueModel<unknown>[]}
   */
  changedOn(pageId) {
    return this.session.readOnly ? [] : this.session.changedOn(pageId);
  }

  /** @returns {boolean} Whether Reset All Service Settings… has anything to reset. */
  get canResetAll() {
    return !this.session.readOnly && this.session.changedSettings().length > 0;
  }

  /**
   * Reset Page…, after asking.
   *
   * @param {string} pageId
   * @param {string} label
   */
  resetPage(pageId, label) {
    const changed = this.changedOn(pageId);
    if (changed.length > 0) {
      this.#host.confirm(resetPageConfirmation(label, changed, this.number), () =>
        this.session.resetChanged(pageId));
    }
  }

  /** Reset All Service Settings…, after asking. */
  resetAll() {
    const changed = this.session.changedSettings();
    if (changed.length > 0) {
      this.#host.confirm(resetAllConfirmation(changed.length), () =>
        this.session.resetChanged(null));
    }
  }

  /**
   * A banner's button.
   *
   * @param {BannerAction} action
   */
  act(action) {
    switch (action) {
      case "start_service":
        void this.#startService();
        break;
      case "restart_service":
        void this.#restartService();
        break;
      case "try_now":
      case "check_again":
        void this.refresh();
        break;
      case "open_logs":
        this.openLogs();
        break;
      case "open_file":
        void this.openFile();
        break;
      case "apply_mine":
        this.session.applyMine();
        break;
      case "keep_file_values":
        this.session.keepFileValues();
        break;
      case "save_again":
        void this.session.flush();
        break;
    }
  }

  /** The Service row's button: Stop Service… or Start Service. */
  pressService() {
    const status = sessionServiceStatus(this.session.status, this.#starting);
    if (status === "running" || status === "incompatible") {
      void this.#stopService();
    } else if (status === "stopped") {
      void this.#startService();
    } else if (status === "off_bus") {
      void this.#restartService();
    }
  }

  openLogs() {
    this.#host.openPath(this.paths.logs);
  }

  /** Opens `config.toml`, or says it is not there yet: allotd writes it with the first save. */
  async openFile() {
    const exists = (await this.#host.exists?.(this.paths.config)) ?? true;
    if (exists) {
      this.#host.openPath(this.paths.config);
    } else {
      this.#notify(CONFIG_MISSING_TEXT);
    }
  }

  #changed() {
    if (!this.#disposed) {
      this.onChange?.();
      this.#announce();
    }
  }

  /** Speaks what changed since the last call, for the page shown. */
  #announce() {
    if (this.#shownPage === null) {
      return;
    }
    const banners = this.#banners(this.#shownPage);
    const text = this.#announcer.update(announcerView(this.session, banners, this.number));
    if (text !== "") {
      this.onAnnounce?.(text);
    }
  }

  /** The session started or stopped answering: a start under way ends, the version is read. */
  #statusChanged() {
    if (this.session.status === "ready") {
      this.#starting = false;
      this.#client
        .healthVersion()
        .then((version) => {
          this.#version = version;
          this.#changed();
        })
        .catch((error) => {
          // The version is only a label, so a failed read does not stop the window.
          if (!(error instanceof CancelledError)) {
            this.#host.log?.(`Allot: cannot read the service version: ${error}`);
          }
        });
    }
  }

  /**
   * A brief notice, unless the window is gone: its host may have destroyed what shows it.
   *
   * @param {string} text
   */
  #notify(text) {
    if (!this.#disposed) {
      this.#host.notify(text);
    }
  }

  /** Stop asks only while leases are active; the stop lasts until a start. */
  async #stopService() {
    const poll = await this.#client.poll().catch(() => null);
    const question = stopConfirmation(poll?.state ?? null);
    const stop = async () => {
      const problem = await this.#stop();
      if (problem !== null) {
        this.#notify(`The service did not stop: ${problem}`);
      }
      await this.refresh();
    };
    if (question === null) {
      await stop();
      return;
    }
    this.#host.confirm(
      { title: STOP_CONFIRM_TITLE, body: question, button: "Stop Service" },
      () => void stop(),
    );
  }

  async #startService() {
    this.#beginStarting();
    const problem = await this.#start();
    if (problem !== null) {
      this.#starting = false;
      this.#notify(`The service did not start: ${problem}`);
    }
    this.#changed();
  }

  /** For a new port or a refused key: through systemd when its unit runs allotd. */
  async #restartService() {
    this.#beginStarting();
    const saved = this.session.setting(PORT_KEY)?.saved;
    // An allotd off the bus cannot be asked to stop, so only its unit can restart it.
    const problem =
      this.session.status === "off_bus"
        ? await this.#launcher.restartUnit()
        : await restartService(this.#client, this.#launcher, this.#timers);
    if (problem === null && this.#reach.kind === "port" && typeof saved === "number") {
      // The restarted allotd listens on the port now in config.toml.
      this.#reach = { kind: "port", port: saved };
      this.#followPort?.(saved);
    }
    if (problem !== null) {
      this.#starting = false;
      this.#notify(`The service did not restart: ${problem}`);
    }
    this.#changed();
  }

  /** Shows Starting… and asks allotd often until it answers or the start times out. */
  #beginStarting() {
    this.#starting = true;
    this.#startedAt = this.#host.now();
    this.#changed();
    const tick = () => {
      this.#startTimer = null;
      if (this.#disposed || !this.#starting) {
        return;
      }
      if (this.#host.now() - this.#startedAt > START_TIMEOUT_MS) {
        this.#starting = false;
        this.#changed();
        return;
      }
      void this.refresh().then(() => {
        if (!this.#disposed) {
          this.#startTimer = this.#timers.setTimeout(tick, START_POLL_MS);
        }
      });
    };
    if (this.#startTimer !== null) {
      this.#timers.clearTimeout(this.#startTimer);
    }
    this.#startTimer = this.#timers.setTimeout(tick, START_POLL_MS);
  }
}
