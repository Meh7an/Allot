// Generated from apps/gnome/allot@mehran.tech/lib/popup-model.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import { indicatorStatus } from "./indicator-status.js";
import { JobAnswers } from "./job-answers.js";
import { JobStops } from "./job-stops.js";
import { resourcesView } from "./resources-view.js";
import { serviceBanner } from "./service-banner.js";
import { defaultSettings } from "./settings.js";
import { panelSnapshot } from "./snapshot.js";
import { StateClock } from "./state-clock.js";
import { HIDDEN_UPDATE, NO_PRESS, updateView } from "./update-view.js";
/** @import { PollResult, ServiceStatus } from "./results.js" */
/** @import { AnswerResult } from "./answer-result.js" */
/** @import { IndicatorStatus } from "./indicator-status.js" */
/** @import { StopKind } from "./job-stops.js" */
/** @import { ResourcesView } from "./resources-view.js" */
/** @import { ServiceBanner } from "./service-banner.js" */
/** @import { TraySettings } from "./settings.js" */
/** @import { PanelSnapshot } from "./snapshot.js" */
/** @import { StopResult } from "./stop-result.js" */
/** @import { UpdatePress, UpdateView } from "./update-view.js" */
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
/**
 * The state the popup and the panel button render: the latest snapshot, the Resources card, the
 * service banner, the settings, the popup's mode, and the Kill, Remove and resize answers of each
 * card.
 */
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
        /**
         * A daemon time as the user's short time of day, for the banner's caption.
         *
         * @type {(ms: number) => string}
         */
        this.timeOfDay = (ms) => new Date(ms).toLocaleTimeString();
        /**
         * Called after every change of `settings`, so the caller can save them.
         *
         * @type {((settings: TraySettings) => void) | null}
         */
        this.onSettingsChanged = null;
        /**
         * Called right before a Kill goes to allotd, so the notification rules know it is ours.
         *
         * @type {((lease: number) => void) | null}
         */
        this.onKillSent = null;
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
         * Called after a change that no poll or press caused: allotd answered a Kill or Remove.
         *
         * @type {((change: ModelChange) => void) | null}
         */
        this.onChange = null;
        /**
         * Called when allotd has answered a Kill or Remove, so the caller can poll at once.
         *
         * @type {((lease: number, kind: StopKind, result: StopResult) => void) | null}
         */
        this.onStopAnswered = null;
        /**
         * Called when allotd has answered an answer to a resize, so the caller can poll at once.
         *
         * @type {((lease: number, answer: ResizeAnswer, result: AnswerResult) => void) | null}
         */
        this.onAnswerDone = null;
        /**
         * Called with what a screen reader says when an answer went through. The card announces a
         * refusal itself.
         *
         * @type {((text: string) => void) | null}
         */
        this.onAnnounce = null;
        this._answers = new JobAnswers();
        /** @type {ServiceStatus} */
        this._status = "starting";
        /** @type {UiState | null} */
        this._shown = null;
        /** @type {UiState | null} */
        this._lastKnown = null;
        /** @type {string | null} */
        this._startProblem = null;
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
        this._status = result.status;
        this._shown = (_a = result.state) !== null && _a !== void 0 ? _a : lastKnown;
        this._lastKnown = lastKnown;
        this._startProblem = startProblem;
        this._clock.received(result.state);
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
        const next = panelSnapshot(this._status, shown, Object.assign(Object.assign({}, (live ? { jobs: this._stops.merge(shown) } : {})), { stops: this._stops.views, answers: this._answers.views, nowMs: this._clock.nowMs, firstRun: { isDone: this.settings.first_run_done, doNotDisturb: this.doNotDisturb } }));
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
     * Changes the settings, shows the change and hands them to be saved.
     *
     * @param {(settings: TraySettings) => void} change
     * @returns {ModelChange}
     */
    updateSettings(change) {
        var _a;
        const next = JSON.parse(JSON.stringify(this.settings));
        change(next);
        if (JSON.stringify(next) === JSON.stringify(this.settings)) {
            return { snapshot: false, indicator: false };
        }
        this.settings = next;
        const shown = this.refresh();
        (_a = this.onSettingsChanged) === null || _a === void 0 ? void 0 : _a.call(this, next);
        return shown;
    }
    /**
     * The Resources card's header: expanded shows the rows, collapsed the summary.
     *
     * @returns {ModelChange}
     */
    toggleResources() {
        return this.updateSettings((settings) => {
            settings.resources_expanded = !settings.resources_expanded;
        });
    }
    /**
     * Shows what a press of Update or Check Now is doing.
     *
     * @param {UpdatePress} press
     * @returns {ModelChange}
     */
    setUpdatePress(press) {
        this.updatePress = press;
        return this.refresh();
    }
    /**
     * The first-run card's Done.
     *
     * @returns {ModelChange}
     */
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
     * Shows whether GNOME's Do Not Disturb is on, in the menu and the first-run card.
     *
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
     * The milliseconds until a card changes by itself (a countdown second or a hold ending), or
     * `null`.
     *
     * @returns {number | null}
     */
    get nextStopChangeMs() {
        return this._stops.nextChangeMs;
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
            var _a, _b, _c;
            const spoken = this._answers.finished(lease, result);
            const change = this.refresh();
            (_a = this.onChange) === null || _a === void 0 ? void 0 : _a.call(this, change);
            if (spoken !== null) {
                (_b = this.onAnnounce) === null || _b === void 0 ? void 0 : _b.call(this, spoken);
            }
            (_c = this.onAnswerDone) === null || _c === void 0 ? void 0 : _c.call(this, lease, answer, result);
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
     * Everything the popup shows, to compare with the last time.
     *
     * @returns {string}
     */
    _shownKey() {
        return JSON.stringify([this.snapshot, this.resources, this.banner, this.update]);
    }
    /**
     * @param {number} lease
     * @param {"kill" | "remove"} kind
     * @returns {Promise<void> | null}
     */
    _send(lease, kind) {
        var _a;
        const stopper = this.stopper;
        if (stopper === null) {
            return null;
        }
        if (kind === "kill") {
            (_a = this.onKillSent) === null || _a === void 0 ? void 0 : _a.call(this, lease);
        }
        const request = kind === "kill" ? stopper.kill(lease) : stopper.remove(lease);
        // The second handler ignores a rejection: only the extension being disabled cancels a stop.
        return request.then((answer) => {
            var _a, _b;
            this._stops.finished(lease, answer);
            const change = this.refresh();
            (_a = this.onChange) === null || _a === void 0 ? void 0 : _a.call(this, change);
            (_b = this.onStopAnswered) === null || _b === void 0 ? void 0 : _b.call(this, lease, kind, answer);
        }, () => { });
    }
}
