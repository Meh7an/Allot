import { Announcer } from "../../gnome/allot@mehran.tech/lib/accessible-text.js";
import { dataPaths } from "../../gnome/allot@mehran.tech/lib/config.js";
import { accessibleName, iconFile } from "../../gnome/allot@mehran.tech/lib/indicator-status.js";
import { openFolderDescription } from "../../gnome/allot@mehran.tech/lib/job-links.js";
import { NotificationRules } from "../../gnome/allot@mehran.tech/lib/notification-rules.js";
import { resetPanel, setToggle } from "../../gnome/allot@mehran.tech/lib/panel-toggles.js";
import { DaemonPoller } from "../../gnome/allot@mehran.tech/lib/poller.js";
import { PopupModel } from "../../gnome/allot@mehran.tech/lib/popup-model.js";
import { SystemdServiceLauncher } from "../../gnome/allot@mehran.tech/lib/service-launcher.js";
import {
  STOP_CONFIRM_TITLE,
  serviceMenuItem,
  stopConfirmation,
} from "../../gnome/allot@mehran.tech/lib/service-menu.js";
import { decodeSettings, encodeSettings } from "../../gnome/allot@mehran.tech/lib/settings.js";
import { SettingsWindowModel } from "../../gnome/allot@mehran.tech/lib/settings-window.js";
import {
  DO_NOT_DISTURB_TEXT,
  WELCOME_BODY,
  WELCOME_TITLE,
} from "../../gnome/allot@mehran.tech/lib/snapshot.js";
import { UpdateActions } from "../../gnome/allot@mehran.tech/lib/update-actions.js";
import { AppIcons } from "./app-icons.js";
import { AppLinks } from "./app-links.js";
import { DEFAULT_PORT, portFromToml, tokenPath } from "./daemon-config.js";
import { DaemonClient } from "./http-client.js";
import {
  CommandRunner,
  XhrTransport,
  copyFile,
  detachedCommand,
  fileExists,
  fileUrl,
  localPath,
  readTextFile,
  serviceSystem,
  showItemsCommand,
  writeTextFile,
} from "./io.js";
import {
  INHIBITED_COMMAND,
  NOTIFY_COMPONENT,
  NOTIFY_EVENT,
  NOTIFY_RC_FILE,
  SETTINGS_ARGV,
  isOffInSettings,
  parseInhibited,
} from "./notification-state.js";
import { Notifier } from "./notifier.js";
import { RowKeeper, listRows } from "./rows.js";

/** @import { ResizeAnswer } from "../../gnome/allot@mehran.tech/contract.g.mjs" */
/** @import { PollResult, ServiceStatus } from "../../gnome/allot@mehran.tech/lib/results.js" */
/** @import { PanelToggle } from "../../gnome/allot@mehran.tech/lib/panel-toggles.js" */
/** @import { WindowHost } from "../../gnome/allot@mehran.tech/lib/settings-window.js" */
/** @import { DataPaths } from "../../gnome/allot@mehran.tech/lib/config.js" */
/** @import { Timers } from "../../gnome/allot@mehran.tech/lib/poller.js" */
/** @import { NotificationButton } from "../../gnome/allot@mehran.tech/lib/notification-text.js" */
/** @import { ModelChange } from "../../gnome/allot@mehran.tech/lib/popup-model.js" */
/** @import { ServiceMenuItem } from "../../gnome/allot@mehran.tech/lib/service-menu.js" */
/** @import { IdleLine } from "../../gnome/allot@mehran.tech/lib/snapshot.js" */
/** @import { JobGroupKind } from "../../gnome/allot@mehran.tech/lib/snapshot.js" */
/** @import { TaskWindows } from "./app-links.js" */
/** @import { XhrFactory } from "./io.js" */
/** @import { NotificationFields, SentNotification } from "./notifier.js" */
/** @import { Row, RowModel } from "./rows.js" */

export {
  DO_NOT_DISTURB_TEXT,
  NOTIFY_COMPONENT,
  NOTIFY_EVENT,
  STOP_CONFIRM_TITLE,
  WELCOME_BODY,
  WELCOME_TITLE,
};

/** Breeze icons for the group headings, the handoff's timer, play and clock. */
export const GROUP_ICONS = {
  benchmark: "chronometer",
  running: "media-playback-start",
  waiting: "clock",
};

export const NOTHING_TEXT = "No jobs running or waiting.";

/** The opacity of the idle header glyph and of the last known jobs while allotd is away. */
export const DIMMED = 0.5;

/** The header glyph while the service is not serving state. */
export const ERROR_ICON = "dialog-error";

/** The header glyph otherwise, under the package's `icons` folder; dimmed while idle. */
export const MARK_ICON_FILE = "allot-mark-symbolic.svg";

/** The Notifications submenu's first line while System Settings has them off. */
export const NOTIFICATIONS_OFF_TEXT = "Turned off in System Settings";

/** The first-run card's line for the same. */
export const NOTIFICATIONS_OFF_CARD_TEXT = "Notifications are turned off in System Settings.";

// Times on the cards tick once a second while the popup is open.
const TICK_MS = 1000;

/**
 * What the widget needs from its QML item.
 *
 * @typedef {object} WidgetHost
 * @property {string} homeUrl `StandardPaths`' home location.
 * @property {string} configUrl `StandardPaths`' config location.
 * @property {string} dataUrl `StandardPaths`' generic data location.
 * @property {string} notifyRcUrl The notifyrc in the package.
 * @property {(command: string) => void} connectSource The executable data source's
 *   `connectSource`; its `onNewData` calls `deliver`.
 * @property {XhrFactory} requests
 * @property {Timers} timers
 * @property {RowModel} rows The ListModel the popup's list shows.
 * @property {(data: Record<string, Row>, animate: boolean) => void} showRows
 *   Hands the views their rows, by key; `animate` is off when the popup opens.
 * @property {(change: ModelChange) => void} onChange Called after the model changed.
 * @property {(fields: NotificationFields) => SentNotification} sendNotification
 * @property {() => void} expand Opens the popup.
 * @property {() => void} collapse Closes the popup.
 * @property {(key: string | null) => void} scrollTo Scrolls the open popup to a row, or the top.
 * @property {TaskWindows} windows
 * @property {(url: string) => boolean} openUrl False when nothing opens the URL.
 * @property {(text: string) => void} announce Says something to a screen reader.
 * @property {(line: string) => void} log
 * @property {(ms: number) => string} [timeOfDay] A daemon time as the user's short time of day.
 * @property {() => number} [now] The clock that ticks times and stops; the tests pass their own.
 * @property {string} [ownVersion] The widget's own version from its metadata, empty for a copy
 *   that is not a release package.
 */

/**
 * @typedef {object} Service
 * @property {DaemonClient} client
 * @property {SystemdServiceLauncher} launcher
 * @property {UpdateActions} updates
 */

/**
 * The widget's state and polling. Plasma's own Keep Open pin is the popup's Stay open: the popup
 * then stays up when another window takes focus. Plasma anchors the popup to the panel, so
 * there is no Pin with dragging.
 */
export class AllotWidget {
  /** @type {PopupModel} */
  model;

  /** @type {DataPaths} */
  paths;

  /**
   * The question the popup's Stop card asks, or empty.
   *
   * @type {string}
   */
  stopQuestion = "";

  /**
   * Allot's notifications are turned off in System Settings.
   *
   * @type {boolean}
   */
  notificationsOff = false;

  #host;
  #runner;
  #transport;
  #keeper;
  #appIcons;
  #links;
  #rules;
  #notifier;
  #configFolder;
  #dataFolder;
  #announcer = new Announcer();
  /** @type {DaemonPoller | null} */
  #poller = null;
  /** @type {Service | null} */
  #service = null;
  /** @type {Array<() => void>} */
  #waitingForService = [];
  #announcing = false;
  /** @type {SettingsWindowModel | null} */
  #settingsWindow = null;
  /** @type {ServiceStatus | null} */
  #lastStatus = null;
  /** @type {unknown} */
  #tick = null;
  /** @type {Promise<void>} */
  #saving = Promise.resolve();
  #expanded = false;
  #stopped = false;

  /** @param {WidgetHost} host */
  constructor(host) {
    this.#host = host;
    this.model = new PopupModel(host.now);
    this.model.onChange = (change) => this.#showChange(change);
    this.model.onStopAnswered = () => this.#poller?.pollNow();
    this.model.onAnswerDone = () => this.#poller?.pollNow();
    this.model.onAnnounce = (text) => this.#announceAnswer(text);
    this.model.onKillSent = (lease) => this.#rules.noteLocalKill(lease);
    this.model.onSettingsChanged = () => this.#saveSettings();
    if (host.timeOfDay !== undefined) {
      this.model.timeOfDay = host.timeOfDay;
    }
    // A copy that is not a release package has no version, and then shows no notes.
    this.model.ownVersion = host.ownVersion === undefined || host.ownVersion === ""
      ? null
      : host.ownVersion;
    this.paths = dataPaths(localPath(host.homeUrl));
    this.#configFolder = localPath(host.configUrl);
    this.#dataFolder = localPath(host.dataUrl);
    this.#runner = new CommandRunner(host.connectSource);
    this.#transport = new XhrTransport(host.requests, host.timers);
    this.#keeper = new RowKeeper(host.rows);
    this.#appIcons = new AppIcons(this.#runner, () => {
      this.#showChange({ snapshot: true, indicator: false });
    });
    this.#links = new AppLinks(host.windows, this.#runner, host.openUrl);
    this.model.linker = this.#links;
    this.model.onLinkDone = () => host.collapse();
    this.#rules = new NotificationRules(host.now);
    this.#notifier = new Notifier({
      send: host.sendNotification,
      onButton: (button, target) => this.#pressNotificationButton(button, target),
      onActivate: (target) => this.#showRow(target),
    });
  }

  /**
   * Reads the settings and the port once, as the other apps do at launch, puts the notifyrc where
   * Plasma looks for it, then polls until `stop`. A widget's package cannot install that file.
   *
   * @returns {Promise<void>}
   */
  async start() {
    const [toml, settings, notifyRc] = await Promise.all([
      readTextFile(this.#runner, this.paths.config),
      readTextFile(this.#runner, this.paths.settings),
      copyFile(
        this.#runner,
        localPath(this.#host.notifyRcUrl),
        `${this.#dataFolder}/knotifications6/${NOTIFY_RC_FILE}`,
      ),
    ]);
    if (this.#stopped) {
      return;
    }
    if (!notifyRc) {
      this.#host.log("Allot: cannot install the notifyrc; notifications will not show");
    }
    this.#showChange(this.model.loadSettings(decodeSettings(settings)));
    this.refreshNotificationState();
    const client = new DaemonClient({
      port: toml === null ? DEFAULT_PORT : portFromToml(toml),
      send: this.#transport.send,
      readToken: () => readTextFile(this.#runner, tokenPath(this.paths.root)),
    });
    this.model.stopper = client;
    this.model.answerer = client;
    const launcher = new SystemdServiceLauncher(
      {
        home: localPath(this.#host.homeUrl),
        configHome: this.#configFolder,
        root: this.paths.root,
      },
      serviceSystem(this.#runner),
    );
    const poller = new DaemonPoller(client, this.#host.timers, {
      launcher,
      ...(this.#host.now === undefined ? {} : { now: this.#host.now }),
    });
    poller.onUpdate = (result) => this.#show(result);
    poller.onError = (error) => this.#host.log(`Allot: updating the widget failed: ${error}`);
    poller.setPopupOpen(this.#expanded);
    this.#poller = poller;
    const updates = new UpdateActions(
      client,
      () => this.#poller?.pollNow(),
      this.#host.now ?? (() => Date.now()),
      (text) => this.#host.log(`Allot: ${text}`),
    );
    updates.listen(() => this.#showChange(this.model.setUpdatePress(updates.press)));
    this.#service = { client, launcher, updates };
    for (const resume of this.#waitingForService.splice(0)) {
      resume();
    }
    try {
      await poller.start();
    } catch (error) {
      this.#host.log(`Allot: polling stopped: ${error}`);
    }
  }

  stop() {
    this.#stopped = true;
    this.#clearTick();
    this.#settingsWindow?.dispose();
    this.#poller?.stop();
    this.#transport.cancel();
  }

  /**
   * The Settings window's model, built on its first open once `start` has made the client, then
   * kept for the widget's life, since the window only hides. It shares the popup's client, so a
   * restart on a new port moves both, and its Start and Stop go through the popup's poller, so the
   * popup follows at once.
   *
   * @param {WindowHost} host
   * @param {(value: number) => string} number Formats a number for the user's locale.
   * @returns {Promise<SettingsWindowModel>}
   */
  async settingsWindow(host, number) {
    const service = this.#service ?? (await this.#serviceReady());
    if (this.#settingsWindow === null) {
      this.#settingsWindow = new SettingsWindowModel({
        client: service.client,
        timers: this.#host.timers,
        launcher: service.launcher,
        paths: this.paths,
        reach: { kind: "port", port: service.client.port },
        followPort: (port) => service.client.usePort(port),
        number,
        updates: service.updates,
        ownVersion: this.model.ownVersion,
        ...(this.#host.timeOfDay === undefined ? {} : { timeOfDay: this.#host.timeOfDay }),
        readStopRecord: () => readTextFile(this.#runner, `${this.paths.root}/stopped.json`),
        host: {
          ...host,
          exists: (path) => fileExists(this.#runner, path),
          log: (text) => this.#host.log(text),
        },
        stop: () => this.#stopService(),
        start: () => this.startService(),
      });
    }
    return this.#settingsWindow;
  }

  /**
   * Show in Folder: the file selected in the file manager, or its folder opened when no file
   * manager answers.
   *
   * @param {string} path
   * @returns {Promise<void>}
   */
  async showInFolder(path) {
    const output = await this.#runner.run(showItemsCommand(path));
    if (output.exitCode !== 0) {
      this.#host.openUrl(fileUrl(path.slice(0, path.lastIndexOf("/"))));
    }
  }

  /**
   * A switch on the Settings window's Panel page.
   *
   * @param {PanelToggle} toggle
   * @param {boolean} on
   */
  setPanelToggle(toggle, on) {
    this.model.updateSettings((settings) => setToggle(settings, toggle, on));
    this.#showPress();
  }

  /** The Panel page's Reset Page…, once confirmed. */
  resetPanel() {
    this.model.updateSettings((settings) => resetPanel(settings));
    this.#showPress();
  }

  /** @returns {Promise<Service>} */
  #serviceReady() {
    return new Promise((resolve) => {
      this.#waitingForService.push(() => {
        if (this.#service !== null) {
          resolve(this.#service);
        }
      });
    });
  }

  /**
   * The executable data source's answers.
   *
   * @param {string} command
   * @param {Record<string, unknown>} data
   */
  deliver(command, data) {
    this.#runner.deliver(command, data);
  }

  /**
   * Follows Plasma's `expanded`: opening polls at once, starts without Keep Open and shows the
   * rows without animating them; closing takes back any Kill? and the Stop card.
   *
   * @param {boolean} expanded
   */
  setExpanded(expanded) {
    this.#expanded = expanded;
    if (expanded) {
      this.model.resetForOpen();
      this.model.refresh();
      this.#announcer.reset();
      this.#render(false);
      this.refreshNotificationState();
    } else {
      this.model.cancelConfirms();
      this.#appIcons.forget();
      this.stopQuestion = "";
    }
    this.#poller?.setPopupOpen(expanded);
    this.#scheduleTick();
  }

  toggleKeepOpen() {
    this.model.toggleStayOpen();
  }

  /**
   * A press of Kill, or of Kill? within its countdown.
   *
   * @param {number} lease
   */
  pressKill(lease) {
    this.model.pressKill(lease);
    this.#showPress();
  }

  /**
   * A press of Remove on a queued request.
   *
   * @param {number} lease
   */
  pressRemove(lease) {
    this.model.pressRemove(lease);
    this.#showPress();
  }

  /**
   * A press of More, Keep or Pin under a running job's resize line.
   *
   * @param {number} lease
   * @param {ResizeAnswer} answer
   */
  pressAnswer(lease, answer) {
    this.model.pressAnswer(lease, answer);
    this.#showPress();
  }

  /**
   * A press of a card's command, or its menu's Show: brings the job's app forward once a command
   * has said whether the job's process still runs.
   *
   * @param {number} lease
   * @returns {Promise<void>}
   */
  async pressShow(lease) {
    for (const group of this.model.snapshot.groups) {
      const job = group.jobs.find((row) => row.id === lease);
      if (job !== undefined) {
        await this.#links.check(job.hostChain);
        break;
      }
    }
    if (!this.#stopped) {
      this.model.pressShow(lease);
    }
  }

  /**
   * A press of a card's project name, or its menu's Open Folder.
   *
   * @param {number} lease
   */
  pressOpenFolder(lease) {
    this.model.pressOpenFolder(lease);
  }

  /**
   * The app a card's command brings forward, looked up on each call.
   *
   * @param {number} lease
   * @returns {string | null}
   */
  appName(lease) {
    return this.model.appName(lease);
  }

  /**
   * What a screen reader says after the project name.
   *
   * @param {string} path
   * @returns {string}
   */
  folderDescription(path) {
    return openFolderDescription(path, localPath(this.#host.homeUrl));
  }

  /**
   * Focus left a Kill? confirm.
   *
   * @param {number} lease
   */
  cancelConfirm(lease) {
    if (this.model.cancelConfirm(lease)) {
      this.#showPress();
    }
  }

  /** Esc takes back a Kill? confirm before it closes the popup. */
  cancelConfirms() {
    if (this.model.cancelConfirms()) {
      this.#showPress();
    }
  }

  /**
   * A leaving row's view has collapsed.
   *
   * @param {string} key
   */
  rowGone(key) {
    this.#keeper.gone(key);
  }

  /** The Resources card's header. */
  toggleResources() {
    this.model.toggleResources();
    this.#showPress();
  }

  /** The first-run card's Done. */
  finishFirstRun() {
    this.model.finishFirstRun();
    this.#showPress();
  }

  /**
   * The banner's Start Service, the panel menu's while allotd is down, or the Settings window's.
   *
   * @returns {Promise<string | null>} `null` when allotd was launched, else why not.
   */
  async startService() {
    const poller = this.#poller;
    if (poller === null) {
      return "the widget has not started yet";
    }
    this.#showChange(this.model.noteStarting());
    const problem = await poller.startService();
    if (problem !== null) {
      this.#host.log(`Allot: cannot start the service: ${problem}`);
    }
    return problem;
  }

  /** The panel menu's service item: with jobs up, Stop asks in the popup first. */
  pressServiceItem() {
    switch (serviceMenuItem(this.model.status).action) {
      case "start":
        this.startService();
        break;
      case "stop": {
        const question = stopConfirmation(this.#poller?.lastKnown ?? null);
        if (question === null) {
          this.#stopService();
        } else {
          this.stopQuestion = question;
          this.#host.expand();
          this.#host.onChange({ snapshot: false, indicator: false });
        }
        break;
      }
      case "restart":
      case "none":
        break;
    }
  }

  /** The Stop card's Stop. */
  confirmStop() {
    this.cancelStop();
    this.#stopService();
  }

  /** The Stop card's Cancel. */
  cancelStop() {
    this.stopQuestion = "";
    this.#host.onChange({ snapshot: false, indicator: false });
  }

  /**
   * Reads whether Plasma would show notifications now: when the popup or More options opens, since
   * Plasma tells the widget of neither switch.
   */
  async refreshNotificationState() {
    const [inhibited, events, plasma] = await Promise.all([
      this.#runner.run(INHIBITED_COMMAND),
      readTextFile(this.#runner, `${this.#configFolder}/${NOTIFY_RC_FILE}`),
      readTextFile(this.#runner, `${this.#configFolder}/plasmanotifyrc`),
    ]);
    if (this.#stopped) {
      return;
    }
    const off = isOffInSettings(events, plasma);
    const doNotDisturb = inhibited.exitCode === 0 && parseInhibited(inhibited.stdout);
    if (off !== this.notificationsOff || doNotDisturb !== this.model.doNotDisturb) {
      this.notificationsOff = off;
      this.model.setDoNotDisturb(doNotDisturb);
      this.#showPress();
    }
  }

  /** The menu's and the first-run card's way to turn notifications back on. */
  openNotificationSettings() {
    this.#runner.run(detachedCommand(SETTINGS_ARGV));
  }

  /** Opens the logs folder. */
  openLogs() {
    this.#host.openUrl(fileUrl(this.paths.logs));
  }

  /** @returns {boolean} */
  get keepOpen() {
    return this.model.isStayOpen;
  }

  /** @returns {string} The panel icon's file under the package's `icons` folder. */
  get iconFile() {
    return iconFile(this.model.indicator.icon);
  }

  /** @returns {string} */
  get accessibleName() {
    return accessibleName(this.model.indicator);
  }

  /** @returns {ServiceMenuItem} */
  get serviceItem() {
    return serviceMenuItem(this.model.status);
  }

  /**
   * What an answer that went through says to a screen reader, while the popup is open.
   *
   * @param {string} text
   */
  #announceAnswer(text) {
    if (this.#expanded) {
      this.#host.announce(text);
    }
  }

  /** @param {PollResult} result */
  #show(result) {
    if (result.status !== this.#lastStatus) {
      this.#lastStatus = result.status;
      const detail = result.version ?? result.detail ?? "";
      this.#host.log(`Allot: service ${result.status}${detail === "" ? "" : `: ${detail}`}`);
    }
    const lastKnown = this.#poller?.lastKnown ?? null;
    const startProblem = this.#poller?.startProblem ?? null;
    this.#service?.updates.observe(result.state?.update ?? null);
    this.#showChange(this.model.apply(result, lastKnown, startProblem));
    this.#notify(result);
    if (this.model.wantsFirstOpen) {
      this.model.noteFirstOpened();
      this.#host.expand();
    }
  }

  /** @param {PollResult} result */
  #notify(result) {
    const update = this.#rules.observe({
      status: result.status,
      live: result.state,
      lastKnown: this.#poller?.lastKnown ?? null,
      toggles: this.model.settings.notifications,
      popupOpen: this.#expanded,
      notificationsOff: this.notificationsOff,
    });
    for (const message of update.show) {
      this.#notifier.show(message, this.iconFile);
      this.#host.log(`Allot: notified ${message.tag}`);
    }
    for (const tag of update.withdraw) {
      this.#notifier.withdraw(tag);
    }
    if (update.announce !== undefined) {
      this.#announceUpdate(update.announce);
    }
  }

  /**
   * Tells allotd the release was announced, so no panel raises it again. allotd keeps offering it
   * until it hears, so one call is in flight at a time.
   *
   * @param {string} version
   * @returns {Promise<void>}
   */
  async #announceUpdate(version) {
    const client = this.#service?.client;
    if (client === undefined || this.#announcing) {
      return;
    }
    this.#announcing = true;
    try {
      const problem = await client.updateAnnounced(version);
      if (problem !== null) {
        this.#host.log(`Allot: cannot record the update notice: ${problem}`);
      }
    } catch (error) {
      // Only the widget going away cancels the request.
      if (!this.#stopped) {
        this.#host.log(`Allot: cannot record the update notice: ${error}`);
      }
    } finally {
      this.#announcing = false;
    }
  }

  /** The banner's Update, or Try Again after an update did not finish. */
  pressUpdate() {
    this.#press(this.#service?.updates.start());
  }

  /** The banner's Check Now. */
  pressCheckUpdate() {
    this.#press(this.#service?.updates.check());
  }

  /**
   * @param {Promise<void> | undefined} press A press, which rejects only with an unexpected error.
   */
  #press(press) {
    press?.catch((error) => this.#host.log(`Allot: update press failed: ${error}`));
  }

  /**
   * @param {NotificationButton} button
   * @param {string | null} target
   */
  #pressNotificationButton(button, target) {
    switch (button) {
      case "start-service":
        this.startService();
        break;
      case "open-logs":
        this.openLogs();
        break;
      case "show":
        this.#showRow(target);
        break;
      case "update":
        this.pressUpdate();
        this.#showRow(target);
        break;
    }
  }

  /** @param {string | null} target */
  #showRow(target) {
    this.#host.expand();
    this.#host.scrollTo(target);
  }

  /** @returns {Promise<string | null>} `null` when allotd accepted, else why not. */
  async #stopService() {
    const poller = this.#poller;
    if (poller === null) {
      return "the widget has not started yet";
    }
    this.#rules.expectStop();
    try {
      const problem = await poller.stopService();
      if (problem !== null) {
        this.#host.log(`Allot: cannot stop the service: ${problem}`);
      }
      return problem;
    } catch (error) {
      // Only the widget going away cancels the request.
      this.#host.log(`Allot: stop not finished: ${error}`);
      return String(error);
    }
  }

  // One write at a time, in order, so a slow one never replaces a newer one.
  #saveSettings() {
    const text = encodeSettings(this.model.settings);
    this.#saving = this.#saving.then(async () => {
      if (!(await writeTextFile(this.#runner, this.paths.settings, text))) {
        this.#host.log(`Allot: cannot save ${this.paths.settings}`);
      }
    });
  }

  #showPress() {
    this.#showChange({ snapshot: true, indicator: true });
  }

  /** @param {ModelChange} change */
  #showChange(change) {
    if (change.snapshot && this.#expanded) {
      this.#render(true);
    }
    if (change.snapshot || change.indicator) {
      this.#host.onChange(change);
    }
    this.#scheduleTick();
  }

  /** @param {boolean} animate */
  #render(animate) {
    const { snapshot } = this.model;
    const text = {
      idle: snapshot.idle === null ? "" : idleText(snapshot.idle),
      nothing: NOTHING_TEXT,
    };
    const rows = listRows(snapshot, this.#appIcons.icon, text, this.notificationsOff);
    this.#keeper.show(rows, animate, (data) => this.#host.showRows(data, animate));
    for (const spoken of this.#announcer.observe(snapshot)) {
      this.#host.announce(spoken);
    }
    for (const spoken of this.#announcer.observeUpdate(this.model.update)) {
      this.#host.announce(spoken);
    }
  }

  /**
   * Wakes up for the next second while the popup is open, and for the next countdown second or
   * hold end either way, since a Removed card still counts for the panel icon.
   */
  #scheduleTick() {
    this.#clearTick();
    if (this.#stopped) {
      return;
    }
    const stop = this.model.nextStopChangeMs;
    const delays = [];
    if (this.#expanded) {
      delays.push(TICK_MS);
    }
    if (stop !== null) {
      delays.push(stop);
    }
    if (delays.length === 0) {
      return;
    }
    this.#tick = this.#host.timers.setTimeout(
      () => {
        this.#tick = null;
        this.#showChange(this.model.refresh());
      },
      Math.max(1, Math.ceil(Math.min(...delays))),
    );
  }

  #clearTick() {
    if (this.#tick !== null) {
      this.#host.timers.clearTimeout(this.#tick);
      this.#tick = null;
    }
  }
}

/**
 * @param {IdleLine} idle
 * @returns {string}
 */
export function idleText(idle) {
  return [idle.label, idle.ids, idle.usage].filter((part) => part !== "").join("  ");
}

/**
 * @param {JobGroupKind} kind
 * @returns {string}
 */
export function groupIcon(kind) {
  return GROUP_ICONS[kind];
}
