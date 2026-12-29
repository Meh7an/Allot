// Generated from apps/gnome/allot@mehran.tech/lib/update-actions.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
var __awaiter = (this && this.__awaiter) || function (thisArg, _arguments, P, generator) {
    function adopt(value) { return value instanceof P ? value : new P(function (resolve) { resolve(value); }); }
    return new (P || (P = Promise))(function (resolve, reject) {
        function fulfilled(value) { try { step(generator.next(value)); } catch (e) { reject(e); } }
        function rejected(value) { try { step(generator["throw"](value)); } catch (e) { reject(e); } }
        function step(result) { result.done ? resolve(result.value) : adopt(result.value).then(fulfilled, rejected); }
        step((generator = generator.apply(thisArg, _arguments || [])).next());
    });
};
import { CancelledError } from "./results.mjs";
import { NO_PRESS } from "./update-view.mjs";
/** @import { UpdateStatus } from "../contract.g.mjs" */
/** @import { UpdateAction, UpdatePress } from "./update-view.mjs" */
/**
 * allotd's update calls, over D-Bus or HTTP. Each resolves with why allotd refused, or `null`,
 * and rejects only with `CancelledError`.
 *
 * @typedef {object} UpdateClient
 * @property {() => Promise<string | null>} checkUpdate
 * @property {() => Promise<string | null>} startUpdate
 */
/**
 * How long an accepted Update stays "Updating…" while the polls still say what they said before
 * it, as one already under way does.
 */
export const START_HOLD_MS = 5000;
/**
 * Update and Check Now, shared by the popup, its update notification and the Settings window.
 * One press at a time.
 */
export class UpdateActions {
    /**
     * @param {UpdateClient} client
     * @param {() => void} pollNow Asks for a poll, which shows what a press changed.
     * @param {() => number} now The local clock in milliseconds.
     * @param {(text: string) => void} [log]
     */
    constructor(client, pollNow, now, log = () => { }) {
        /** @type {UpdatePress} */
        this.press = NO_PRESS;
        /** @type {string | null} */
        this._state = null;
        /** @type {string | null} */
        this._pressedIn = null;
        /** @type {number | null} */
        this._acceptedAt = null;
        /** @type {Array<() => void>} */
        this._listeners = [];
        this._client = client;
        this._pollNow = pollNow;
        this._now = now;
        this._log = log;
    }
    /**
     * Calls `listener` when a press or allotd's answer to it changes `press`; a poll passed to
     * `observe` does not, since that poll is about to be shown. The popup and the Settings window
     * share one set of actions.
     *
     * @param {() => void} listener
     */
    listen(listener) {
        this._listeners.push(listener);
    }
    /**
     * Takes a poll's update status before it is shown: a refusal or an accepted Update gives way
     * once allotd's state moves on.
     *
     * @param {UpdateStatus | null | undefined} update
     */
    observe(update) {
        var _a;
        this._state = (_a = update === null || update === void 0 ? void 0 : update.state) !== null && _a !== void 0 ? _a : null;
        const moved = this._state !== this._pressedIn;
        const acceptedAt = this._acceptedAt;
        const held = acceptedAt !== null && this._now() - acceptedAt < START_HOLD_MS;
        const over = this.press.problem === null ? acceptedAt !== null && (moved || !held) : moved;
        if (over) {
            this._acceptedAt = null;
            this.press = NO_PRESS;
        }
    }
    /** @returns {Promise<void>} */
    check() {
        return this._run("checking", "check", () => this._client.checkUpdate());
    }
    /** @returns {Promise<void>} */
    start() {
        return this._run("starting", "update", () => this._client.startUpdate());
    }
    /**
     * @param {UpdateAction} action
     * @param {string} name
     * @param {() => Promise<string | null>} send
     */
    _run(action, name, send) {
        return __awaiter(this, void 0, void 0, function* () {
            if (this.press.pending !== "none") {
                return;
            }
            this._pressedIn = this._state;
            this._acceptedAt = null;
            this._set({ pending: action, problem: null });
            let problem;
            try {
                problem = yield send();
            }
            catch (error) {
                // The extension is being disabled, which no one needs told about.
                if (error instanceof CancelledError) {
                    return;
                }
                throw error;
            }
            this._log(problem === null ? `${name} asked for` : `${name} refused: ${problem}`);
            if (problem !== null) {
                this._set({ pending: "none", problem });
            }
            else if (action === "starting") {
                this._acceptedAt = this._now();
            }
            else {
                this._set(NO_PRESS);
            }
            this._pollNow();
        });
    }
    /** @param {UpdatePress} press */
    _set(press) {
        this.press = press;
        for (const listener of this._listeners) {
            listener();
        }
    }
}
