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
  /** @type {Map<number, Pending>} */
  #answers = new Map();
  /** @type {UiState | null} */
  #seen = null;

  /**
   * The cards with an answer under way or refused.
   *
   * @returns {Map<number, AnswerView>}
   */
  get views() {
    /** @type {Map<number, AnswerView>} */
    const views = new Map();
    this.#answers.forEach((answer, lease) => views.set(lease, answer.view));
    return views;
  }

  /**
   * An answer to this job is on its way, so its card shows no Kill.
   *
   * @param {number} lease
   * @returns {boolean}
   */
  isSending(lease) {
    return this.#answers.get(lease)?.view.phase === "sending";
  }

  /**
   * Takes a poll's live state; an answer is dropped once its job is no longer running.
   *
   * @param {UiState} state
   */
  observe(state) {
    this.#seen = state;
    for (const lease of [...this.#answers.keys()]) {
      if (!state.active.some((job) => job.lease.id === lease)) {
        this.#answers.delete(lease);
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
    const job = this.#seen?.active.find((active) => active.lease.id === lease);
    if (job === undefined || this.isSending(lease)) {
      return false;
    }
    this.#answers.set(lease, {
      kind: answer,
      name: job.process?.name ?? job.lease.label,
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
    const answer = this.#answers.get(lease);
    if (answer === undefined || answer.view.phase !== "sending") {
      return null;
    }
    if (!result.answered) {
      answer.view = { phase: "failed", message: result.text };
      return null;
    }
    this.#answers.delete(lease);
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
