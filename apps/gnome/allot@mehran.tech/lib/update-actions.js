import { CancelledError } from "./results.js";
import { NO_PRESS } from "./update-view.js";

/** @import { UpdateStatus } from "../contract.g.mjs" */
/** @import { UpdateAction, UpdatePress } from "./update-view.js" */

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
  /** @type {UpdatePress} */
  press = NO_PRESS;

  #client;
  #pollNow;
  #now;
  #log;
  /** @type {string | null} */
  #state = null;
  /** @type {string | null} */
  #pressedIn = null;
  /** @type {number | null} */
  #acceptedAt = null;
  /** @type {Array<() => void>} */
  #listeners = [];

  /**
   * @param {UpdateClient} client
   * @param {() => void} pollNow Asks for a poll, which shows what a press changed.
   * @param {() => number} now The local clock in milliseconds.
   * @param {(text: string) => void} [log]
   */
  constructor(client, pollNow, now, log = () => {}) {
    this.#client = client;
    this.#pollNow = pollNow;
    this.#now = now;
    this.#log = log;
  }

  /**
   * Calls `listener` when a press or allotd's answer to it changes `press`; a poll passed to
   * `observe` does not, since that poll is about to be shown. The popup and the Settings window
   * share one set of actions.
   *
   * @param {() => void} listener
   */
  listen(listener) {
    this.#listeners.push(listener);
  }

  /**
   * Takes a poll's update status before it is shown: a refusal or an accepted Update gives way
   * once allotd's state moves on.
   *
   * @param {UpdateStatus | null | undefined} update
   */
  observe(update) {
    this.#state = update?.state ?? null;
    const moved = this.#state !== this.#pressedIn;
    const acceptedAt = this.#acceptedAt;
    const held = acceptedAt !== null && this.#now() - acceptedAt < START_HOLD_MS;
    const over = this.press.problem === null ? acceptedAt !== null && (moved || !held) : moved;
    if (over) {
      this.#acceptedAt = null;
      this.press = NO_PRESS;
    }
  }

  /** @returns {Promise<void>} */
  check() {
    return this.#run("checking", "check", () => this.#client.checkUpdate());
  }

  /** @returns {Promise<void>} */
  start() {
    return this.#run("starting", "update", () => this.#client.startUpdate());
  }

  /**
   * @param {UpdateAction} action
   * @param {string} name
   * @param {() => Promise<string | null>} send
   */
  async #run(action, name, send) {
    if (this.press.pending !== "none") {
      return;
    }
    this.#pressedIn = this.#state;
    this.#acceptedAt = null;
    this.#set({ pending: action, problem: null });
    let problem;
    try {
      problem = await send();
    } catch (error) {
      // The extension is being disabled, which no one needs told about.
      if (error instanceof CancelledError) {
        return;
      }
      throw error;
    }
    this.#log(problem === null ? `${name} asked for` : `${name} refused: ${problem}`);
    if (problem !== null) {
      this.#set({ pending: "none", problem });
    } else if (action === "starting") {
      this.#acceptedAt = this.#now();
    } else {
      this.#set(NO_PRESS);
    }
    this.#pollNow();
  }

  /** @param {UpdatePress} press */
  #set(press) {
    this.press = press;
    for (const listener of this.#listeners) {
      listener();
    }
  }
}
