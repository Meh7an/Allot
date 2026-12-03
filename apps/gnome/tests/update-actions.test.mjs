import assert from "node:assert/strict";
import { test } from "node:test";

import { CancelledError } from "../allot@mehran.tech/lib/results.js";
import { START_HOLD_MS, UpdateActions } from "../allot@mehran.tech/lib/update-actions.js";
import { NO_PRESS } from "../allot@mehran.tech/lib/update-view.js";
import { settleAll } from "./settings-support.mjs";

/** @import { UpdateStatus } from "../allot@mehran.tech/contract.g.mjs" */

/**
 * @param {UpdateStatus["state"]} state
 * @returns {UpdateStatus}
 */
function status(state) {
  return {
    announce: null,
    checked_at_ms: null,
    installed: "0.6.1",
    latest: "0.7.0",
    notes: [],
    reason: null,
    release_url: null,
    state,
  };
}

/** Update actions over a client the test answers for, and a clock it moves. */
function actions() {
  const client = {
    /** @type {string[]} */
    calls: [],
    /** @type {string | null} */
    refusal: null,
    /** @type {Promise<string | null> | null} */
    pending: null,
    checkUpdate() {
      this.calls.push("check");
      return this.pending ?? Promise.resolve(this.refusal);
    },
    startUpdate() {
      this.calls.push("start");
      return this.pending ?? Promise.resolve(this.refusal);
    },
  };
  let nowMs = 0;
  let polls = 0;
  /** @type {string[]} */
  const log = [];
  const subject = new UpdateActions(
    client,
    () => (polls += 1),
    () => nowMs,
    (line) => log.push(line),
  );
  let changes = 0;
  subject.listen(() => (changes += 1));
  return {
    subject,
    client,
    log,
    polls: () => polls,
    changes: () => changes,
    advance: (/** @type {number} */ ms) => {
      nowMs += ms;
    },
  };
}

test("Check Now asks allotd, polls, and leaves nothing pressed", async () => {
  const { subject, client, polls, changes } = actions();

  const done = subject.check();
  assert.deepEqual(subject.press, { pending: "checking", problem: null });
  await done;

  assert.deepEqual(client.calls, ["check"]);
  assert.deepEqual(subject.press, NO_PRESS);
  assert.equal(polls(), 1);
  assert.equal(changes(), 2);
});

test("a refusal stays until allotd's state moves on", async () => {
  const { subject, client } = actions();
  subject.observe(status("available"));
  client.refusal = "an update is already running";

  await subject.start();
  assert.deepEqual(subject.press, { pending: "none", problem: "an update is already running" });

  subject.observe(status("available"));
  assert.equal(subject.press.problem, "an update is already running");

  subject.observe(status("installing"));
  assert.deepEqual(subject.press, NO_PRESS);
});

test("an accepted Update shows Updating… until allotd says so or five seconds pass", async () => {
  const held = actions();
  held.subject.observe(status("available"));
  await held.subject.start();
  assert.deepEqual(held.subject.press, { pending: "starting", problem: null });
  assert.equal(held.polls(), 1);

  // The hold keeps "Updating…" until a poll shows allotd has moved on.
  held.advance(START_HOLD_MS - 1);
  held.subject.observe(status("available"));
  assert.equal(held.subject.press.pending, "starting");

  held.advance(1);
  held.subject.observe(status("available"));
  assert.deepEqual(held.subject.press, NO_PRESS);

  const moved = actions();
  moved.subject.observe(status("available"));
  await moved.subject.start();
  moved.subject.observe(status("installing"));
  assert.deepEqual(moved.subject.press, NO_PRESS);
});

test("one press at a time", async () => {
  const { subject, client } = actions();
  /** @type {(value: string | null) => void} */
  let answer = () => {};
  client.pending = new Promise((resolve) => {
    answer = resolve;
  });

  const first = subject.start();
  await subject.check();
  await subject.start();
  assert.deepEqual(client.calls, ["start"]);
  assert.equal(subject.press.pending, "starting");

  answer(null);
  await first;
  assert.equal(subject.press.pending, "starting");

  subject.observe(status("installing"));
  assert.deepEqual(subject.press, NO_PRESS);
});

test("the extension going away ends a press quietly", async () => {
  const { subject, client, polls } = actions();
  client.pending = Promise.reject(new CancelledError());

  await subject.check();

  assert.equal(polls(), 0);
});

test("an unexpected error is not swallowed", async () => {
  const { subject, client } = actions();
  client.pending = Promise.reject(new Error("broken"));

  await assert.rejects(subject.start(), /broken/);
});

test("every listener hears of a press", async () => {
  const { subject } = actions();
  let second = 0;
  subject.listen(() => (second += 1));

  await subject.check();
  await settleAll();

  assert.equal(second, 2);
});
