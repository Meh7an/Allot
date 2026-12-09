// Generated from apps/gnome/allot@mehran.tech/lib/job-answers.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import * as format from "./format.js";
/** @import { ResizeAnswer, UiState } from "../contract.g.mjs" */
/** @import { AnswerResult } from "./answer-result.js" */
/**
 * - `sending`: the answer is on its way to allotd; the strip is hidden and the line reads
 *   `Answering…`.
 * - `failed`: allotd refused or did not answer; the line says why in red and the strip comes
 *   back.
 *
 * @typedef {"sending" | "failed"} AnswerPhase
 */
/**
 * What this popup is doing to one running job's resize, as its card shows it.
 *
 * @typedef {object} AnswerView
 * @property {AnswerPhase} phase
 * @property {string} message
 *   Failed: why not; empty otherwise.
 */
/**
 * @typedef {object} Pending
 * @property {ResizeAnswer} kind
 * @property {string} name
 *   The job's name, for the announcement.
 * @property {AnswerView} view
 */
/**
 * The answer state of every running card: an answer to allotd's resize on its way, and the
 * refusal that holds until the next answer or the job's end. One answer at a time per lease; an
 * answer that goes through leaves no state, as the next poll carries the hold.
 */
export class JobAnswers {
    constructor() {
        /** @type {Map<number, Pending>} */
        this._answers = new Map();
        /** @type {UiState | null} */
        this._seen = null;
    }
    /**
     * The cards with an answer under way or refused.
     *
     * @returns {Map<number, AnswerView>}
     */
    get views() {
        /** @type {Map<number, AnswerView>} */
        const views = new Map();
        this._answers.forEach((answer, lease) => views.set(lease, answer.view));
        return views;
    }
    /**
     * An answer to this job is on its way, so its card shows no Kill.
     *
     * @param {number} lease
     * @returns {boolean}
     */
    isSending(lease) {
        var _a;
        return ((_a = this._answers.get(lease)) === null || _a === void 0 ? void 0 : _a.view.phase) === "sending";
    }
    /**
     * Takes a poll's live state; an answer is dropped once its job is no longer running.
     *
     * @param {UiState} state
     */
    observe(state) {
        this._seen = state;
        for (const lease of [...this._answers.keys()]) {
            if (!state.active.some((job) => job.lease.id === lease)) {
                this._answers.delete(lease);
            }
        }
    }
    /**
     * A press of More, Keep or Pin.
     *
     * @param {number} lease
     * @param {ResizeAnswer} answer
     * @returns {boolean} True when the caller sends the answer to allotd and reports back with
     *   `finished`.
     */
    press(lease, answer) {
        var _a, _b;
        var _c;
        const job = (_a = this._seen) === null || _a === void 0 ? void 0 : _a.active.find((active) => active.lease.id === lease);
        if (job === undefined || this.isSending(lease)) {
            return false;
        }
        this._answers.set(lease, {
            kind: answer,
            name: (_c = (_b = job.process) === null || _b === void 0 ? void 0 : _b.name) !== null && _c !== void 0 ? _c : job.lease.label,
            view: { phase: "sending", message: "" },
        });
        return true;
    }
    /**
     * allotd's reply to an answer `press` sent.
     *
     * @param {number} lease
     * @param {AnswerResult} result
     * @returns {string | null} What a screen reader says when the answer went through, for example
     *   `cargo kept at 6 cores`; otherwise `null`, as a refusal shows on the card.
     */
    finished(lease, result) {
        const answer = this._answers.get(lease);
        if (answer === undefined || answer.view.phase !== "sending") {
            return null;
        }
        if (!result.answered) {
            answer.view = { phase: "failed", message: result.text };
            return null;
        }
        this._answers.delete(lease);
        const size = result.cores === null ? "its size" : format.cores(result.cores);
        switch (answer.kind) {
            case "more":
                return `${answer.name} grew to ${size}`;
            case "keep":
                return `${answer.name} kept at ${size}`;
            case "pin":
                return `${answer.name} pinned to ${size}`;
        }
    }
}
