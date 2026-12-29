// Generated from apps/gnome/allot@mehran.tech/lib/answer-result.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
/** @import { AnswerResponse } from "../contract.g.mjs" */
/**
 * What allotd answered an answer to a resize from the popup.
 *
 * @typedef {object} AnswerResult
 * @property {boolean} answered
 *   allotd took the answer.
 * @property {number | null} cores
 *   Answered: the cores the lease holds after the answer.
 * @property {number | null} ramMb
 *   Answered: the RAM the lease holds after the answer, in MB; 0 when it reserves none.
 * @property {string} text
 *   Not answered: why not, as allotd or the client words it; empty otherwise.
 */
/**
 * @param {AnswerResponse} response
 * @returns {AnswerResult}
 */
export function taken(response) {
    const { cores, ram_mb: ramMb } = response.lease.profile;
    return { answered: true, cores, ramMb, text: "" };
}
/**
 * @param {string} why
 * @returns {AnswerResult}
 */
export function refused(why) {
    return { answered: false, cores: null, ramMb: null, text: why };
}
