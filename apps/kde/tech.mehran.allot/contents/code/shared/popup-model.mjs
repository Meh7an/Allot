// Generated from apps/gnome/allot@mehran.tech/lib/popup-model.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import { indicatorStatus } from "./indicator-status.mjs";
import { JobAnswers } from "./job-answers.mjs";
import { NOTE_MS, bringNote, folderNote } from "./job-links.mjs";
import { JobStops } from "./job-stops.mjs";
import { resourcesView } from "./resources-view.mjs";
import { serviceBanner } from "./service-banner.mjs";
import { defaultSettings } from "./settings.mjs";
import { panelSnapshot } from "./snapshot.mjs";
import { StateClock } from "./state-clock.mjs";
import { HIDDEN_UPDATE, NO_PRESS, updateView } from "./update-view.mjs";
/** @import { PollResult, ServiceStatus } from "./results.mjs" */
/** @import { AnswerResult } from "./answer-result.mjs" */
/** @import { IndicatorStatus } from "./indicator-status.mjs" */
/** @import { JobLinker, LinkState } from "./job-links.mjs" */
/** @import { StopKind } from "./job-stops.mjs" */
/** @import { ResourcesView } from "./resources-view.mjs" */
/** @import { ServiceBanner } from "./service-banner.mjs" */
/** @import { TraySettings } from "./settings.mjs" */
/** @import { JobRow, PanelSnapshot } from "./snapshot.mjs" */
/** @import { StopResult } from "./stop-result.mjs" */
/** @import { UpdatePress, UpdateView } from "./update-view.mjs" */
/** @import { ResizeAnswer, UiState } from "../contract.g.mjs" */
/**
 * How the popup behaves. GNOME keeps the shell's own UI above app windows, so Stay open and
 * Pin both float; Pin adds dragging.
 *
 * - `light-dismiss`: holds the pointer and keyboard; closes on a click elsewhere or Esc.
 * - `stay-open`: lets go of input and stays under the panel button until closed from it.
 * - `pinned`: Stay open, draggable by its header to anywhere on any monitor.
 *
 * @typedef {"light-dismiss" | "stay-open" | "pinned"} PopupMode
 */
/**
 * What changed in one update, so the UI rebuilds only what it must.
 *
 * @typedef {object} ModelChange
 * @property {boolean} snapshot
 *   Anything the popup shows: the snapshot, the Resources card or a banner.
 * @property {boolean} indicator
 */
/**
 * Ends leases on the user's behalf: a panel's client, or a fake for the tests and scenarios.
 * Both calls resolve with allotd's answer and reject only with `CancelledError`.
 *
 * @typedef {object} JobStopper
 * @property {(lease: number) => Promise<StopResult>} kill
 * @property {(lease: number) => Promise<StopResult>} remove
 */
/**
 * Answers a resize on the user's behalf: a panel's client, or a fake for the tests. It resolves
 * with allotd's answer and rejects only with `CancelledError`.
 *
 * @typedef {object} JobAnswerer
 * @property {(lease: number, answer: ResizeAnswer) => Promise<AnswerResult>} answer
 */
/** The state the popup and the panel button render. */
export class PopupModel {
    /**
     * Until the first poll answers, the service is assumed to be starting.
     *
     * @param {() => number} [now] The local clock in milliseconds that ticks times and stops; the
     *   tests pass their own.
     */
    constructor(now = () => Date.now()) {
        /**
         * The banner while the service is down, else `null`.
         *
         * @type {ServiceBanner | null}
         */
        this.banner = null;
        /**
         * The update banner of the popup, hidden unless a release is out, installing or not installed,
         * or `allot update` left a note for this panel.
         *
         * @type {UpdateView}
         */
        this.update = HIDDEN_UPDATE;
        /**
         * What a press of Update or Check Now is doing; set by whoever owns the `UpdateActions`.
         *
         * @type {UpdatePress}
         */
        this.updatePress = NO_PRESS;
        /**
         * This panel's own version, or `null` for a copy that does not know it. Its notes from
         * `allot update` show only while it differs from the installed one.
         *
         * @type {string | null}
         */
        this.ownVersion = null;
        /** @type {TraySettings} */
        this.settings = defaultSettings();
        /** @type {PopupMode} */
        this.mode = "light-dismiss";
        /**
         * GNOME's Do Not Disturb hides banners, which the menu and the first-run card say.
         *
         * @type {boolean}
         */
        this.doNotDisturb = false;
        /** @type {(ms: number) => string} */
        this.timeOfDay = (ms) => new Date(ms).toLocaleTimeString();
        /** @type {(settings: TraySettings) => void} */
        this.onSettingsChanged = () => { };
        /**
         * Called right before a Kill goes to allotd, so the notification rules know it is ours.
         *
         * @type {(lease: number) => void}
         */
        this.onKillSent = () => { };
        /**
         * Sends Kill and Remove; without one, presses only change the cards.
         *
         * @type {JobStopper | null}
         */
        this.stopper = null;
        /**
         * Sends the answers to a resize; without one, answers do nothing.
         *
         * @type {JobAnswerer | null}
         */
        this.answerer = null;
        /**
         * Brings a job's app forward and opens its folder; without one, links do nothing.
         *
         * @type {JobLinker | null}
         */
        this.linker = null;
        /**
         * Called when a link worked and the popup is not kept open, so the caller can close it.
         *
         * @type {() => void}
         */
        this.onLinkDone = () => { };
        /**
         * Called after a change that no poll or press caused: allotd answered a Kill or Remove, or a
         * link's outcome came in.
         *
         * @type {(change: ModelChange) => void}
         */
        this.onChange = () => { };
        /**
         * Called when allotd has answered a Kill or Remove, so the caller can poll at once.
         *
         * @type {(lease: number, kind: StopKind, result: StopResult) => void}
         */
        this.onStopAnswered = () => { };
        /**
         * Called when allotd has answered an answer to a resize, so the caller can poll at once.
         *
         * @type {(lease: number, answer: ResizeAnswer, result: AnswerResult) => void}
         */
        this.onAnswerDone = () => { };
        /**
         * Called with what a screen reader says when an answer went through or a link failed. The card
         * announces a refused answer itself.
         *
         * @type {(text: string) => void}
         */
        this.onAnnounce = () => { };
        this._answers = new JobAnswers();
        /**
         * The host app's name by lease, kept because a gone app no longer has a window to ask.
         *
         * @type {Map<number, string>}
         */
        this._appNames = new Map();
        /** @type {Set<number>} */
        this._appGone = new Set();
        /** @type {Map<number, { text: string, untilMs: number }>} */
        this._notes = new Map();
        /** @type {ServiceStatus} */
        this._status = "starting";
        /** @type {UiState | null} */
        this._shown = null;
        /** @type {UiState | null} */
        this._lastKnown = null;
        /** @type {string | null} */
        this._startProblem = null;
        this._now = now;
        this._stops = new JobStops(now);
        this._clock = new StateClock(now);
        this.snapshot = panelSnapshot("starting", null);
        this.indicator = indicatorStatus(this.snapshot);
        this.resources = resourcesView("starting", null, this.settings.meters, false);
        this._snapshotKey = this._shownKey();
        this._indicatorKey = JSON.stringify(this.indicator);
    }
    /**
     * Shows a poll; while allotd is not running, the jobs come from `lastKnown`.
     *
     * @param {PollResult} result
     * @param {UiState | null} lastKnown
     * @param {string | null} [startProblem] Why the last Start Service failed, for the banner.
     * @returns {ModelChange}
     */
    apply(result, lastKnown, startProblem = null) {
        var _a;
        var _b;
        this._status = result.status;
        this._shown = (_b = result.state) !== null && _b !== void 0 ? _b : lastKnown;
        this._lastKnown = lastKnown;
        this._startProblem = startProblem;
        this._clock.received(result.state);
        this._appGone.clear();
        const leases = new Set((_a = this._shown) === null || _a === void 0 ? void 0 : _a.active.map((job) => job.lease.id));
        for (const lease of [...this._appNames.keys()]) {
            if (!leases.has(lease)) {
                this._appNames.delete(lease);
            }
        }
        if (result.state === null) {
            this._stops.cancelConfirms();
        }
        else {
            this._stops.observe(result.state);
            this._answers.observe(result.state);
        }
        return this.refresh();
    }
    /**
     * Rebuilds the snapshot for the current moment, so times tick between polls.
     *
     * @returns {ModelChange}
     */
    refresh() {
        var _a, _b;
        this._stops.expire();
        const shown = this._shown;
        const live = this._status === "running" && shown !== null;
        const next = panelSnapshot(this._status, shown, Object.assign(Object.assign({}, (live ? { jobs: this._stops.merge(shown) } : {})), { stops: this._stops.views, answers: this._answers.views, nowMs: this._clock.nowMs, firstRun: { isDone: this.settings.first_run_done, doNotDisturb: this.doNotDisturb }, links: this._linkState() }));
        this.snapshot = next;
        this.resources = resourcesView(this._status, shown, this.settings.meters, this.settings.resources_expanded);
        this.banner = serviceBanner(this._status, this._lastKnown, this._startProblem, this.timeOfDay);
        // Without a live state there is no update to show, and so no moment to compare it with.
        this.update = updateView(this._status, (_a = shown === null || shown === void 0 ? void 0 : shown.update) !== null && _a !== void 0 ? _a : null, this.updatePress, this.ownVersion, { nowMs: (_b = this._clock.nowMs) !== null && _b !== void 0 ? _b : 0, timeOfDay: this.timeOfDay });
        // Updating St actors for an unchanged state would churn for nothing.
        const snapshotKey = this._shownKey();
        if (snapshotKey === this._snapshotKey) {
            return { snapshot: false, indicator: false };
        }
        this._snapshotKey = snapshotKey;
        const indicator = indicatorStatus(next);
        const indicatorKey = JSON.stringify(indicator);
        if (indicatorKey === this._indicatorKey) {
            return { snapshot: true, indicator: false };
        }
        this.indicator = indicator;
        this._indicatorKey = indicatorKey;
        return { snapshot: true, indicator: true };
    }
    /**
     * The status of the latest poll, or `starting` after a press of Start Service.
     *
     * @returns {ServiceStatus}
     */
    get status() {
        return this._status;
    }
    /**
     * Replaces the settings as read at startup, without saving them again.
     *
     * @param {TraySettings} settings
     * @returns {ModelChange}
     */
    loadSettings(settings) {
        this.settings = settings;
        return this.refresh();
    }
    /**
     * @param {(settings: TraySettings) => void} change
     * @returns {ModelChange}
     */
    updateSettings(change) {
        const next = JSON.parse(JSON.stringify(this.settings));
        change(next);
        if (JSON.stringify(next) === JSON.stringify(this.settings)) {
            return { snapshot: false, indicator: false };
        }
        this.settings = next;
        const shown = this.refresh();
        this.onSettingsChanged(next);
        return shown;
    }
    /** @returns {ModelChange} */
    toggleResources() {
        return this.updateSettings((settings) => {
            settings.resources_expanded = !settings.resources_expanded;
        });
    }
    /**
     * @param {UpdatePress} press
     * @returns {ModelChange}
     */
    setUpdatePress(press) {
        this.updatePress = press;
        return this.refresh();
    }
    /** @returns {ModelChange} */
    finishFirstRun() {
        return this.updateSettings((settings) => {
            settings.first_run_done = true;
        });
    }
    /**
     * The first-run card shows for the first time ever: the popup should open by itself, once.
     *
     * @returns {boolean}
     */
    get wantsFirstOpen() {
        return this.snapshot.welcome !== null && !this.settings.first_run_shown;
    }
    /**
     * The popup opened by itself, which it does not do again. Noted at the opening itself, so a
     * shell that stops before it can open tries again next time.
     *
     * @returns {ModelChange}
     */
    noteFirstOpened() {
        return this.updateSettings((settings) => {
            settings.first_run_shown = true;
        });
    }
    /**
     * @param {boolean} on
     * @returns {ModelChange}
     */
    setDoNotDisturb(on) {
        this.doNotDisturb = on;
        return this.refresh();
    }
    /**
     * Start Service was pressed: the banner shows Starting… until the next poll says otherwise.
     *
     * @returns {ModelChange}
     */
    noteStarting() {
        this._status = "starting";
        this._startProblem = null;
        return this.refresh();
    }
    /**
     * The milliseconds until a card changes by itself (a countdown second, or a hold or a failure
     * note ending), or `null`.
     *
     * @returns {number | null}
     */
    get nextStopChangeMs() {
        const stop = this._stops.nextChangeMs;
        const now = this._now();
        const waits = [...this._notes.values()].map((note) => Math.max(0, note.untilMs - now));
        if (stop !== null) {
            waits.push(stop);
        }
        return waits.length === 0 ? null : Math.min(...waits);
    }
    /**
     * Whether a Kill? confirm is up, which Esc cancels before it closes the popup.
     *
     * @returns {boolean}
     */
    get isConfirming() {
        return this._stops.isConfirming;
    }
    /**
     * A press of Kill, or of Kill? within its countdown; read `snapshot` afterwards.
     *
     * @param {number} lease
     * @returns {Promise<void> | null} The request to allotd when the press sends one, for the
     *   tests to await.
     */
    pressKill(lease) {
        // A card answering a resize has no Kill.
        if (this._answers.isSending(lease)) {
            return null;
        }
        const press = this._stops.pressKill(lease);
        this.refresh();
        return press === "send" ? this._send(lease, "kill") : null;
    }
    /**
     * A press of Remove on a queued request; read `snapshot` afterwards.
     *
     * @param {number} lease
     * @returns {Promise<void> | null} The request to allotd when the press sends one.
     */
    pressRemove(lease) {
        const sends = this._stops.pressRemove(lease);
        this.refresh();
        return sends ? this._send(lease, "remove") : null;
    }
    /**
     * A press of More, Keep or Pin under a running job's resize line; read `snapshot` afterwards.
     *
     * @param {number} lease
     * @param {ResizeAnswer} answer
     * @returns {Promise<void> | null} The request to allotd when the press sends one, for the
     *   tests to await.
     */
    pressAnswer(lease, answer) {
        const answerer = this.answerer;
        this._stops.expire();
        // Kill and an answer never run together on one card.
        if (answerer === null ||
            this._stops.views.has(lease) ||
            !this._answers.press(lease, answer)) {
            return null;
        }
        this.refresh();
        // The second handler ignores a rejection: only the extension being disabled cancels an answer.
        return answerer.answer(lease, answer).then((result) => {
            const spoken = this._answers.finished(lease, result);
            const change = this.refresh();
            this.onChange(change);
            if (spoken !== null) {
                this.onAnnounce(spoken);
            }
            this.onAnswerDone(lease, answer, result);
        }, () => { });
    }
    /**
     * The display name of the app a card's command brings forward, for its tooltip, its menu and a
     * screen reader. It is looked up on each call, since the app's window can come and go.
     *
     * @param {number} lease
     * @returns {string | null}
     */
    appName(lease) {
        var _a;
        const row = this._row(lease);
        if (this.linker !== null && row !== null && row.hostChain.length > 0) {
            const name = this.linker.appName(row.hostChain, row.session.projectPath);
            if (name !== null) {
                this._appNames.set(lease, name);
            }
        }
        return (_a = this._appNames.get(lease)) !== null && _a !== void 0 ? _a : null;
    }
    /**
     * A press of a card's command, or its menu's Show: brings the job's app forward.
     *
     * @param {number} lease
     */
    pressShow(lease) {
        const row = this._row(lease);
        if (this.linker === null || row === null || !row.links.command) {
            return;
        }
        const app = this.appName(lease);
        // The popup goes first: a window that opened while it held the keyboard gets the focus when it
        // lets go, which would take it from the window brought forward.
        const outcome = this.linker.bring(row.hostChain, row.session.projectPath, () => this._closeUnlessKept());
        if (outcome === "gone") {
            this._appGone.add(lease);
        }
        this._showNote(lease, bringNote(outcome, app));
    }
    /**
     * A press of a card's project name, or its menu's Open Folder: opens the folder.
     *
     * @param {number} lease
     * @returns {Promise<void> | null} The opening when the project name is a link, for the tests to
     *   await.
     */
    pressOpenFolder(lease) {
        const row = this._row(lease);
        if (this.linker === null || row === null || !row.links.folder) {
            return null;
        }
        const { project, projectPath } = row.session;
        // The second handler ignores a rejection: only the extension being disabled cancels it.
        return this.linker.openFolder(projectPath).then((outcome) => {
            this._showNote(lease, folderNote(outcome, project));
            if (outcome === "opened") {
                this._closeUnlessKept();
            }
        }, () => { });
    }
    /**
     * Focus left a Kill? confirm: it goes back to Kill.
     *
     * @param {number} lease
     * @returns {boolean} True when the confirm was cancelled.
     */
    cancelConfirm(lease) {
        if (!this._stops.cancel(lease)) {
            return false;
        }
        this.refresh();
        return true;
    }
    /**
     * Esc, or the popup closing: every Kill? goes back to Kill.
     *
     * @returns {boolean} True when any confirm was cancelled.
     */
    cancelConfirms() {
        if (!this._stops.cancelConfirms()) {
            return false;
        }
        this.refresh();
        return true;
    }
    /** Opening from the panel always starts in light-dismiss mode. */
    resetForOpen() {
        this.mode = "light-dismiss";
    }
    /** Stay open on, or off; turning it off also unpins. */
    toggleStayOpen() {
        this.mode = this.mode === "light-dismiss" ? "stay-open" : "light-dismiss";
    }
    /** Pin exists only while Stay open is on. */
    togglePinned() {
        switch (this.mode) {
            case "light-dismiss":
                break;
            case "stay-open":
                this.mode = "pinned";
                break;
            case "pinned":
                this.mode = "stay-open";
                break;
        }
    }
    /** @returns {boolean} */
    get isStayOpen() {
        return this.mode !== "light-dismiss";
    }
    /** @returns {boolean} */
    get isPinned() {
        return this.mode === "pinned";
    }
    /**
     * @param {number} lease
     * @returns {JobRow | null}
     */
    _row(lease) {
        for (const group of this.snapshot.groups) {
            const row = group.jobs.find((job) => job.id === lease);
            if (row !== undefined) {
                return row;
            }
        }
        return null;
    }
    /**
     * A failure keeps the popup open and shows its note, which a second press restarts.
     *
     * @param {number} lease
     * @param {string} note Empty when the link worked, which ends an earlier note.
     */
    _showNote(lease, note) {
        if (note === "") {
            this._notes.delete(lease);
        }
        else {
            this._notes.set(lease, { text: note, untilMs: this._now() + NOTE_MS });
        }
        this.onChange(this.refresh());
        if (note !== "") {
            this.onAnnounce(note);
        }
    }
    _closeUnlessKept() {
        if (!this.isStayOpen) {
            this.onLinkDone();
        }
    }
    /** @returns {LinkState} */
    _linkState() {
        const now = this._now();
        /** @type {Map<number, string>} */
        const notes = new Map();
        for (const [lease, note] of [...this._notes]) {
            if (note.untilMs > now) {
                notes.set(lease, note.text);
            }
            else {
                this._notes.delete(lease);
            }
        }
        return { appGone: this._appGone, notes };
    }
    /** @returns {string} */
    _shownKey() {
        return JSON.stringify([this.snapshot, this.resources, this.banner, this.update]);
    }
    /**
     * @param {number} lease
     * @param {"kill" | "remove"} kind
     * @returns {Promise<void> | null}
     */
    _send(lease, kind) {
        const stopper = this.stopper;
        if (stopper === null) {
            return null;
        }
        if (kind === "kill") {
            this.onKillSent(lease);
        }
        const request = kind === "kill" ? stopper.kill(lease) : stopper.remove(lease);
        // The second handler ignores a rejection: only the extension being disabled cancels a stop.
        return request.then((answer) => {
            this._stops.finished(lease, answer);
            const change = this.refresh();
            this.onChange(change);
            this.onStopAnswered(lease, kind, answer);
        }, () => { });
    }
}
