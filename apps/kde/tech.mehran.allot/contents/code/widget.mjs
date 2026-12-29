// Generated from apps/kde/src/widget.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
var __awaiter = (this && this.__awaiter) || function (thisArg, _arguments, P, generator) {
    function adopt(value) { return value instanceof P ? value : new P(function (resolve) { resolve(value); }); }
    return new (P || (P = Promise))(function (resolve, reject) {
        function fulfilled(value) { try { step(generator.next(value)); } catch (e) { reject(e); } }
        function rejected(value) { try { step(generator["throw"](value)); } catch (e) { reject(e); } }
        function step(result) { result.done ? resolve(result.value) : adopt(result.value).then(fulfilled, rejected); }
        step((generator = generator.apply(thisArg, _arguments || [])).next());
    });
};
import { Announcer } from "./shared/accessible-text.mjs";
import { dataPaths } from "./shared/config.mjs";
import { accessibleName, iconFile } from "./shared/indicator-status.mjs";
import { openFolderDescription } from "./shared/job-links.mjs";
import { NotificationRules } from "./shared/notification-rules.mjs";
import { resetPanel, setToggle } from "./shared/panel-toggles.mjs";
import { DaemonPoller } from "./shared/poller.mjs";
import { PopupModel } from "./shared/popup-model.mjs";
import { SystemdServiceLauncher } from "./shared/service-launcher.mjs";
import { STOP_CONFIRM_TITLE, serviceMenuItem, stopConfirmation, } from "./shared/service-menu.mjs";
import { decodeSettings, encodeSettings } from "./shared/settings.mjs";
import { SettingsWindowModel } from "./shared/settings-window.mjs";
import { DO_NOT_DISTURB_TEXT, WELCOME_BODY, WELCOME_TITLE, } from "./shared/snapshot.mjs";
import { UpdateActions } from "./shared/update-actions.mjs";
import { AppIcons } from "./app-icons.mjs";
import { AppLinks } from "./app-links.mjs";
import { DEFAULT_PORT, portFromToml, tokenPath } from "./daemon-config.mjs";
import { DaemonClient } from "./http-client.mjs";
import { CommandRunner, XhrTransport, copyFile, detachedCommand, fileExists, fileUrl, localPath, readTextFile, serviceSystem, showItemsCommand, writeTextFile, } from "./io.mjs";
import { INHIBITED_COMMAND, NOTIFY_COMPONENT, NOTIFY_EVENT, NOTIFY_RC_FILE, SETTINGS_ARGV, isOffInSettings, parseInhibited, } from "./notification-state.mjs";
import { Notifier } from "./notifier.mjs";
import { RowKeeper, listRows } from "./rows.mjs";
/** @import { ResizeAnswer } from "./contract.g.mjs" */
/** @import { PollResult, ServiceStatus } from "./shared/results.mjs" */
/** @import { PanelToggle } from "./shared/panel-toggles.mjs" */
/** @import { WindowHost } from "./shared/settings-window.mjs" */
/** @import { DataPaths } from "./shared/config.mjs" */
/** @import { Timers } from "./shared/poller.mjs" */
/** @import { NotificationButton } from "./shared/notification-text.mjs" */
/** @import { ModelChange } from "./shared/popup-model.mjs" */
/** @import { ServiceMenuItem } from "./shared/service-menu.mjs" */
/** @import { IdleLine } from "./shared/snapshot.mjs" */
/** @import { JobGroupKind } from "./shared/snapshot.mjs" */
/** @import { TaskWindows } from "./app-links.mjs" */
/** @import { XhrFactory } from "./io.mjs" */
/** @import { NotificationFields, SentNotification } from "./notifier.mjs" */
/** @import { Row, RowModel } from "./rows.mjs" */
export { DO_NOT_DISTURB_TEXT, NOTIFY_COMPONENT, NOTIFY_EVENT, STOP_CONFIRM_TITLE, WELCOME_BODY, WELCOME_TITLE, };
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
    /** @param {WidgetHost} host */
    constructor(host) {
        /**
         * The question the popup's Stop card asks, or empty.
         *
         * @type {string}
         */
        this.stopQuestion = "";
        /**
         * Allot's notifications are turned off in System Settings.
         *
         * @type {boolean}
         */
        this.notificationsOff = false;
        this._announcer = new Announcer();
        /** @type {DaemonPoller | null} */
        this._poller = null;
        /** @type {Service | null} */
        this._service = null;
        /** @type {Array<() => void>} */
        this._waitingForService = [];
        this._announcing = false;
        /** @type {SettingsWindowModel | null} */
        this._settingsWindow = null;
        /** @type {ServiceStatus | null} */
        this._lastStatus = null;
        /** @type {unknown} */
        this._tick = null;
        /** @type {Promise<void>} */
        this._saving = Promise.resolve();
        this._expanded = false;
        this._stopped = false;
        this._host = host;
        this.model = new PopupModel(host.now);
        this.model.onChange = (change) => this._showChange(change);
        this.model.onStopAnswered = () => { var _a; return (_a = this._poller) === null || _a === void 0 ? void 0 : _a.pollNow(); };
        this.model.onAnswerDone = () => { var _a; return (_a = this._poller) === null || _a === void 0 ? void 0 : _a.pollNow(); };
        this.model.onAnnounce = (text) => this._announceAnswer(text);
        this.model.onKillSent = (lease) => this._rules.noteLocalKill(lease);
        this.model.onSettingsChanged = () => this._saveSettings();
        if (host.timeOfDay !== undefined) {
            this.model.timeOfDay = host.timeOfDay;
        }
        // A copy that is not a release package has no version, and then shows no notes.
        this.model.ownVersion = host.ownVersion === undefined || host.ownVersion === ""
            ? null
            : host.ownVersion;
        this.paths = dataPaths(localPath(host.homeUrl));
        this._configFolder = localPath(host.configUrl);
        this._dataFolder = localPath(host.dataUrl);
        this._runner = new CommandRunner(host.connectSource);
        this._transport = new XhrTransport(host.requests, host.timers);
        this._keeper = new RowKeeper(host.rows);
        this._appIcons = new AppIcons(this._runner, () => {
            this._showChange({ snapshot: true, indicator: false });
        });
        this._links = new AppLinks(host.windows, this._runner, host.openUrl);
        this.model.linker = this._links;
        this.model.onLinkDone = () => host.collapse();
        this._rules = new NotificationRules(host.now);
        this._notifier = new Notifier({
            send: host.sendNotification,
            onButton: (button, target) => this._pressNotificationButton(button, target),
            onActivate: (target) => this._showRow(target),
        });
    }
    /**
     * Reads the settings and the port once, as the other apps do at launch, puts the notifyrc where
     * Plasma looks for it, then polls until `stop`. A widget's package cannot install that file.
     *
     * @returns {Promise<void>}
     */
    start() {
        return __awaiter(this, void 0, void 0, function* () {
            var _a;
            const [toml, settings, notifyRc] = yield Promise.all([
                readTextFile(this._runner, this.paths.config),
                readTextFile(this._runner, this.paths.settings),
                copyFile(this._runner, localPath(this._host.notifyRcUrl), `${this._dataFolder}/knotifications6/${NOTIFY_RC_FILE}`),
            ]);
            if (this._stopped) {
                return;
            }
            if (!notifyRc) {
                this._host.log("Allot: cannot install the notifyrc; notifications will not show");
            }
            this._showChange(this.model.loadSettings(decodeSettings(settings)));
            this.refreshNotificationState();
            const client = new DaemonClient({
                port: toml === null ? DEFAULT_PORT : portFromToml(toml),
                send: this._transport.send,
                readToken: () => readTextFile(this._runner, tokenPath(this.paths.root)),
            });
            this.model.stopper = client;
            this.model.answerer = client;
            const launcher = new SystemdServiceLauncher({
                home: localPath(this._host.homeUrl),
                configHome: this._configFolder,
                root: this.paths.root,
            }, serviceSystem(this._runner));
            const poller = new DaemonPoller(client, this._host.timers, Object.assign({ launcher }, (this._host.now === undefined ? {} : { now: this._host.now })));
            poller.onUpdate = (result) => this._show(result);
            poller.onError = (error) => this._host.log(`Allot: updating the widget failed: ${error}`);
            poller.setPopupOpen(this._expanded);
            this._poller = poller;
            const updates = new UpdateActions(client, () => { var _a; return (_a = this._poller) === null || _a === void 0 ? void 0 : _a.pollNow(); }, (_a = this._host.now) !== null && _a !== void 0 ? _a : (() => Date.now()), (text) => this._host.log(`Allot: ${text}`));
            updates.listen(() => this._showChange(this.model.setUpdatePress(updates.press)));
            this._service = { client, launcher, updates };
            for (const resume of this._waitingForService.splice(0)) {
                resume();
            }
            try {
                yield poller.start();
            }
            catch (error) {
                this._host.log(`Allot: polling stopped: ${error}`);
            }
        });
    }
    stop() {
        var _a, _b;
        this._stopped = true;
        this._clearTick();
        (_a = this._settingsWindow) === null || _a === void 0 ? void 0 : _a.dispose();
        (_b = this._poller) === null || _b === void 0 ? void 0 : _b.stop();
        this._transport.cancel();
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
    settingsWindow(host, number) {
        return __awaiter(this, void 0, void 0, function* () {
            var _a;
            const service = (_a = this._service) !== null && _a !== void 0 ? _a : (yield this._serviceReady());
            if (this._settingsWindow === null) {
                this._settingsWindow = new SettingsWindowModel(Object.assign(Object.assign({ client: service.client, timers: this._host.timers, launcher: service.launcher, paths: this.paths, reach: { kind: "port", port: service.client.port }, followPort: (port) => service.client.usePort(port), number, updates: service.updates, ownVersion: this.model.ownVersion }, (this._host.timeOfDay === undefined ? {} : { timeOfDay: this._host.timeOfDay })), { readStopRecord: () => readTextFile(this._runner, `${this.paths.root}/stopped.json`), host: Object.assign(Object.assign({}, host), { exists: (path) => fileExists(this._runner, path), log: (text) => this._host.log(text) }), stop: () => this._stopService(), start: () => this.startService() }));
            }
            return this._settingsWindow;
        });
    }
    /**
     * Show in Folder: the file selected in the file manager, or its folder opened when no file
     * manager answers.
     *
     * @param {string} path
     * @returns {Promise<void>}
     */
    showInFolder(path) {
        return __awaiter(this, void 0, void 0, function* () {
            const output = yield this._runner.run(showItemsCommand(path));
            if (output.exitCode !== 0) {
                this._host.openUrl(fileUrl(path.slice(0, path.lastIndexOf("/"))));
            }
        });
    }
    /**
     * A switch on the Settings window's Panel page.
     *
     * @param {PanelToggle} toggle
     * @param {boolean} on
     */
    setPanelToggle(toggle, on) {
        this.model.updateSettings((settings) => setToggle(settings, toggle, on));
        this._showPress();
    }
    /** The Panel page's Reset Page…, once confirmed. */
    resetPanel() {
        this.model.updateSettings((settings) => resetPanel(settings));
        this._showPress();
    }
    /** @returns {Promise<Service>} */
    _serviceReady() {
        return new Promise((resolve) => {
            this._waitingForService.push(() => {
                if (this._service !== null) {
                    resolve(this._service);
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
        this._runner.deliver(command, data);
    }
    /**
     * Follows Plasma's `expanded`: opening polls at once, starts without Keep Open and shows the
     * rows without animating them; closing takes back any Kill? and the Stop card.
     *
     * @param {boolean} expanded
     */
    setExpanded(expanded) {
        var _a;
        this._expanded = expanded;
        if (expanded) {
            this.model.resetForOpen();
            this.model.refresh();
            this._announcer.reset();
            this._render(false);
            this.refreshNotificationState();
        }
        else {
            this.model.cancelConfirms();
            this._appIcons.forget();
            this.stopQuestion = "";
        }
        (_a = this._poller) === null || _a === void 0 ? void 0 : _a.setPopupOpen(expanded);
        this._scheduleTick();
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
        this._showPress();
    }
    /**
     * A press of Remove on a queued request.
     *
     * @param {number} lease
     */
    pressRemove(lease) {
        this.model.pressRemove(lease);
        this._showPress();
    }
    /**
     * A press of More, Keep or Pin under a running job's resize line.
     *
     * @param {number} lease
     * @param {ResizeAnswer} answer
     */
    pressAnswer(lease, answer) {
        this.model.pressAnswer(lease, answer);
        this._showPress();
    }
    /**
     * A press of a card's command, or its menu's Show: brings the job's app forward once a command
     * has said whether the job's process still runs.
     *
     * @param {number} lease
     * @returns {Promise<void>}
     */
    pressShow(lease) {
        return __awaiter(this, void 0, void 0, function* () {
            for (const group of this.model.snapshot.groups) {
                const job = group.jobs.find((row) => row.id === lease);
                if (job !== undefined) {
                    yield this._links.check(job.hostChain);
                    break;
                }
            }
            if (!this._stopped) {
                this.model.pressShow(lease);
            }
        });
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
        return openFolderDescription(path, localPath(this._host.homeUrl));
    }
    /**
     * Focus left a Kill? confirm.
     *
     * @param {number} lease
     */
    cancelConfirm(lease) {
        if (this.model.cancelConfirm(lease)) {
            this._showPress();
        }
    }
    /** Esc takes back a Kill? confirm before it closes the popup. */
    cancelConfirms() {
        if (this.model.cancelConfirms()) {
            this._showPress();
        }
    }
    /**
     * A leaving row's view has collapsed.
     *
     * @param {string} key
     */
    rowGone(key) {
        this._keeper.gone(key);
    }
    /** The Resources card's header. */
    toggleResources() {
        this.model.toggleResources();
        this._showPress();
    }
    /** The first-run card's Done. */
    finishFirstRun() {
        this.model.finishFirstRun();
        this._showPress();
    }
    /**
     * The banner's Start Service, the panel menu's while allotd is down, or the Settings window's.
     *
     * @returns {Promise<string | null>} `null` when allotd was launched, else why not.
     */
    startService() {
        return __awaiter(this, void 0, void 0, function* () {
            const poller = this._poller;
            if (poller === null) {
                return "the widget has not started yet";
            }
            this._showChange(this.model.noteStarting());
            const problem = yield poller.startService();
            if (problem !== null) {
                this._host.log(`Allot: cannot start the service: ${problem}`);
            }
            return problem;
        });
    }
    /** The panel menu's service item: with jobs up, Stop asks in the popup first. */
    pressServiceItem() {
        var _a;
        var _b;
        switch (serviceMenuItem(this.model.status).action) {
            case "start":
                this.startService();
                break;
            case "stop": {
                const question = stopConfirmation((_b = (_a = this._poller) === null || _a === void 0 ? void 0 : _a.lastKnown) !== null && _b !== void 0 ? _b : null);
                if (question === null) {
                    this._stopService();
                }
                else {
                    this.stopQuestion = question;
                    this._host.expand();
                    this._host.onChange({ snapshot: false, indicator: false });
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
        this._stopService();
    }
    /** The Stop card's Cancel. */
    cancelStop() {
        this.stopQuestion = "";
        this._host.onChange({ snapshot: false, indicator: false });
    }
    /**
     * Reads whether Plasma would show notifications now: when the popup or More options opens, since
     * Plasma tells the widget of neither switch.
     */
    refreshNotificationState() {
        return __awaiter(this, void 0, void 0, function* () {
            const [inhibited, events, plasma] = yield Promise.all([
                this._runner.run(INHIBITED_COMMAND),
                readTextFile(this._runner, `${this._configFolder}/${NOTIFY_RC_FILE}`),
                readTextFile(this._runner, `${this._configFolder}/plasmanotifyrc`),
            ]);
            if (this._stopped) {
                return;
            }
            const off = isOffInSettings(events, plasma);
            const doNotDisturb = inhibited.exitCode === 0 && parseInhibited(inhibited.stdout);
            if (off !== this.notificationsOff || doNotDisturb !== this.model.doNotDisturb) {
                this.notificationsOff = off;
                this.model.setDoNotDisturb(doNotDisturb);
                this._showPress();
            }
        });
    }
    /** The menu's and the first-run card's way to turn notifications back on. */
    openNotificationSettings() {
        this._runner.run(detachedCommand(SETTINGS_ARGV));
    }
    /** Opens the logs folder. */
    openLogs() {
        this._host.openUrl(fileUrl(this.paths.logs));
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
    _announceAnswer(text) {
        if (this._expanded) {
            this._host.announce(text);
        }
    }
    /** @param {PollResult} result */
    _show(result) {
        var _a, _b, _c, _d;
        var _e, _f, _g, _h, _j;
        if (result.status !== this._lastStatus) {
            this._lastStatus = result.status;
            const detail = (_f = (_e = result.version) !== null && _e !== void 0 ? _e : result.detail) !== null && _f !== void 0 ? _f : "";
            this._host.log(`Allot: service ${result.status}${detail === "" ? "" : `: ${detail}`}`);
        }
        const lastKnown = (_g = (_a = this._poller) === null || _a === void 0 ? void 0 : _a.lastKnown) !== null && _g !== void 0 ? _g : null;
        const startProblem = (_h = (_b = this._poller) === null || _b === void 0 ? void 0 : _b.startProblem) !== null && _h !== void 0 ? _h : null;
        (_c = this._service) === null || _c === void 0 ? void 0 : _c.updates.observe((_j = (_d = result.state) === null || _d === void 0 ? void 0 : _d.update) !== null && _j !== void 0 ? _j : null);
        this._showChange(this.model.apply(result, lastKnown, startProblem));
        this._notify(result);
        if (this.model.wantsFirstOpen) {
            this.model.noteFirstOpened();
            this._host.expand();
        }
    }
    /** @param {PollResult} result */
    _notify(result) {
        var _a;
        var _b;
        const update = this._rules.observe({
            status: result.status,
            live: result.state,
            lastKnown: (_b = (_a = this._poller) === null || _a === void 0 ? void 0 : _a.lastKnown) !== null && _b !== void 0 ? _b : null,
            toggles: this.model.settings.notifications,
            popupOpen: this._expanded,
            notificationsOff: this.notificationsOff,
        });
        for (const message of update.show) {
            this._notifier.show(message, this.iconFile);
            this._host.log(`Allot: notified ${message.tag}`);
        }
        for (const tag of update.withdraw) {
            this._notifier.withdraw(tag);
        }
        if (update.announce !== undefined) {
            this._announceUpdate(update.announce);
        }
    }
    /**
     * Tells allotd the release was announced, so no panel raises it again. allotd keeps offering it
     * until it hears, so one call is in flight at a time.
     *
     * @param {string} version
     * @returns {Promise<void>}
     */
    _announceUpdate(version) {
        return __awaiter(this, void 0, void 0, function* () {
            var _a;
            const client = (_a = this._service) === null || _a === void 0 ? void 0 : _a.client;
            if (client === undefined || this._announcing) {
                return;
            }
            this._announcing = true;
            try {
                const problem = yield client.updateAnnounced(version);
                if (problem !== null) {
                    this._host.log(`Allot: cannot record the update notice: ${problem}`);
                }
            }
            catch (error) {
                // Only the widget going away cancels the request.
                if (!this._stopped) {
                    this._host.log(`Allot: cannot record the update notice: ${error}`);
                }
            }
            finally {
                this._announcing = false;
            }
        });
    }
    /** The banner's Update, or Try Again after an update did not finish. */
    pressUpdate() {
        var _a;
        this._press((_a = this._service) === null || _a === void 0 ? void 0 : _a.updates.start());
    }
    /** The banner's Check Now. */
    pressCheckUpdate() {
        var _a;
        this._press((_a = this._service) === null || _a === void 0 ? void 0 : _a.updates.check());
    }
    /**
     * @param {Promise<void> | undefined} press A press, which rejects only with an unexpected error.
     */
    _press(press) {
        press === null || press === void 0 ? void 0 : press.catch((error) => this._host.log(`Allot: update press failed: ${error}`));
    }
    /**
     * @param {NotificationButton} button
     * @param {string | null} target
     */
    _pressNotificationButton(button, target) {
        switch (button) {
            case "start-service":
                this.startService();
                break;
            case "open-logs":
                this.openLogs();
                break;
            case "show":
                this._showRow(target);
                break;
            case "update":
                this.pressUpdate();
                this._showRow(target);
                break;
        }
    }
    /** @param {string | null} target */
    _showRow(target) {
        this._host.expand();
        this._host.scrollTo(target);
    }
    /** @returns {Promise<string | null>} `null` when allotd accepted, else why not. */
    _stopService() {
        return __awaiter(this, void 0, void 0, function* () {
            const poller = this._poller;
            if (poller === null) {
                return "the widget has not started yet";
            }
            this._rules.expectStop();
            try {
                const problem = yield poller.stopService();
                if (problem !== null) {
                    this._host.log(`Allot: cannot stop the service: ${problem}`);
                }
                return problem;
            }
            catch (error) {
                // Only the widget going away cancels the request.
                this._host.log(`Allot: stop not finished: ${error}`);
                return String(error);
            }
        });
    }
    // One write at a time, in order, so a slow one never replaces a newer one.
    _saveSettings() {
        const text = encodeSettings(this.model.settings);
        this._saving = this._saving.then(() => __awaiter(this, void 0, void 0, function* () {
            if (!(yield writeTextFile(this._runner, this.paths.settings, text))) {
                this._host.log(`Allot: cannot save ${this.paths.settings}`);
            }
        }));
    }
    _showPress() {
        this._showChange({ snapshot: true, indicator: true });
    }
    /** @param {ModelChange} change */
    _showChange(change) {
        if (change.snapshot && this._expanded) {
            this._render(true);
        }
        if (change.snapshot || change.indicator) {
            this._host.onChange(change);
        }
        this._scheduleTick();
    }
    /** @param {boolean} animate */
    _render(animate) {
        const { snapshot } = this.model;
        const text = {
            idle: snapshot.idle === null ? "" : idleText(snapshot.idle),
            nothing: NOTHING_TEXT,
        };
        const rows = listRows(snapshot, this._appIcons.icon, text, this.notificationsOff);
        this._keeper.show(rows, animate, (data) => this._host.showRows(data, animate));
        for (const spoken of this._announcer.observe(snapshot)) {
            this._host.announce(spoken);
        }
        for (const spoken of this._announcer.observeUpdate(this.model.update)) {
            this._host.announce(spoken);
        }
    }
    /**
     * Wakes up for the next second while the popup is open, and for the next countdown second or
     * hold end either way, since a Removed card still counts for the panel icon.
     */
    _scheduleTick() {
        this._clearTick();
        if (this._stopped) {
            return;
        }
        const stop = this.model.nextStopChangeMs;
        const delays = [];
        if (this._expanded) {
            delays.push(TICK_MS);
        }
        if (stop !== null) {
            delays.push(stop);
        }
        if (delays.length === 0) {
            return;
        }
        this._tick = this._host.timers.setTimeout(() => {
            this._tick = null;
            this._showChange(this.model.refresh());
        }, Math.max(1, Math.ceil(Math.min(...delays))));
    }
    _clearTick() {
        if (this._tick !== null) {
            this._host.timers.clearTimeout(this._tick);
            this._tick = null;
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
