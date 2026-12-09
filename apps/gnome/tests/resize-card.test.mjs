import assert from "node:assert/strict";
import { test } from "node:test";

import { detailText } from "../allot@mehran.tech/lib/accessible-text.js";
import { JobAnswers } from "../allot@mehran.tech/lib/job-answers.js";
import * as jobCard from "../allot@mehran.tech/lib/job-card.js";
import { PopupModel } from "../allot@mehran.tech/lib/popup-model.js";
import { panelSnapshot } from "../allot@mehran.tech/lib/snapshot.js";
import { NOW_MS, decodeState, leaseId, stateJson } from "./handoff.mjs";

/** @import { UiState } from "../allot@mehran.tech/contract.g.mjs" */
/** @import { AnswerResult } from "../allot@mehran.tech/lib/answer-result.js" */
/** @import { AnswerView } from "../allot@mehran.tech/lib/job-answers.js" */
/** @import { StopView } from "../allot@mehran.tech/lib/job-stops.js" */

// The sample cargo job: process cargo, pid 18244, lease 1, 8 cores and 4 GB.
const RESERVATION = "cargo 18244 · 3.5 of 8 cores · 4 GB";
const CARGO = leaseId("cargo");

/**
 * The sample cargo lease after allotd lowered it from 8 to 3.5 cores two minutes ago, with a
 * change made to its JSON first.
 *
 * @param {(lease: any, json: any) => void} [edit]
 * @returns {UiState}
 */
function lowered(edit = () => {}) {
  /** @type {any} */
  const json = stateJson({ run: ["cargo"] });
  const lease = json.active[0].lease;
  lease.profile.cores = 3.5;
  lease.asked_cores = 8;
  lease.min_cores = 4;
  lease.resizes = [
    {
      at_ms: NOW_MS - 120_000,
      from_cores: 8,
      to_cores: 3.5,
      cause: "measured_below",
      measured_cores: 2.6,
    },
  ];
  edit(lease, json);
  return decodeState(json);
}

/**
 * @param {object} [fields] Fields of the lease's only resize.
 * @returns {(lease: any) => void}
 */
function resizedAs(fields = {}) {
  return (lease) => {
    Object.assign(lease.resizes[0], fields);
  };
}

/**
 * @param {UiState} state
 * @param {StopView | null} [stop]
 * @param {AnswerView | null} [answer]
 */
function cardOf(state, stop = null, answer = null) {
  const [job] = state.active;
  assert.ok(job);
  return jobCard.forActive(job, NOW_MS, false, stop, answer);
}

/** @type {AnswerView} */
const SENDING = { phase: "sending", message: "" };

test("a measured lowering shows the change, what was used and when", () => {
  const card = cardOf(lowered());

  assert.equal(card.detail, "Lowered 8 → 3.5 cores · used ~2.6");
  assert.equal(card.detailTooltip, `${RESERVATION}\nLowered by allotd 2 min ago`);
  assert.equal(card.icon, "resize");
  assert.equal(card.time, "3:06 / ~5:00");
  assert.equal(card.action, "kill");
  assert.equal(card.detailIsDanger, false);
});

test("a lowering without a measurement leaves the used part out", () => {
  const card = cardOf(lowered(resizedAs({ measured_cores: null })));

  assert.equal(card.detail, "Lowered 8 → 3.5 cores");
});

test("a measured raise shows the change and what was used", () => {
  const card = cardOf(
    lowered(
      resizedAs({ cause: "measured_above", from_cores: 4, to_cores: 6, measured_cores: 6.4 }),
    ),
  );

  assert.equal(card.detail, "Raised 4 → 6 cores · used ~6.4");
  assert.ok(card.detailTooltip.endsWith("\nRaised by allotd 2 min ago"));
});

test("any other cause, even an unknown one, is plainly resized and offers no strip", () => {
  for (const cause of ["asked_more", "kept", "pinned", "from_a_newer_allotd"]) {
    const card = cardOf(lowered(resizedAs({ cause })));

    assert.equal(card.detail, "Resized 8 → 3.5 cores", cause);
    assert.ok(card.detailTooltip.endsWith("\nResized by allotd 2 min ago"), cause);
    assert.equal(card.answers, null, cause);
  }
});

test("a held run reads Kept and says allotd stopped resizing", () => {
  const card = cardOf(lowered((lease) => (lease.resize_hold = "held")));

  assert.equal(card.detail, "Kept at 3.5 cores");
  assert.equal(card.detailTooltip, `${RESERVATION}\nallotd no longer resizes this run`);
  assert.equal(card.icon, "resize");
  assert.equal(card.answers, null);
});

test("a pinned run reads Pinned and says every run reserves it", () => {
  const card = cardOf(lowered((lease) => (lease.resize_hold = "pinned")));

  assert.equal(card.detail, "Pinned at 3.5 cores");
  assert.equal(card.detailTooltip, `${RESERVATION}\nEvery run of this job reserves 3.5 cores`);
  assert.equal(card.answers, null);
});

test("one core reads singular", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.profile.cores = 1;
      lease.resize_hold = "pinned";
    }),
  );

  assert.equal(card.detail, "Pinned at 1 core");
  assert.ok(card.detailTooltip.endsWith("\nEvery run of this job reserves 1 core"));
});

test("a hold without a resize still shows", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.resize_hold = "pinned";
      lease.resizes = [];
    }),
  );

  assert.equal(card.detail, "Pinned at 3.5 cores");
});

test("an unknown hold is plainly resized, without a strip or a second tooltip line", () => {
  const card = cardOf(lowered((lease) => (lease.resize_hold = "from_a_newer_allotd")));

  assert.equal(card.detail, "Resized 8 → 3.5 cores");
  assert.equal(card.detailTooltip, RESERVATION);
  assert.equal(card.answers, null);
});

test("without a resize or a hold the card reads as before", () => {
  const card = cardOf(lowered((lease) => (lease.resizes = [])));

  assert.equal(card.detail, RESERVATION);
  assert.equal(card.detailTooltip, RESERVATION);
  assert.equal(card.icon, "none");
  assert.equal(card.answers, null);
});

test("a measured resize offers More, Keep and Pin by the asked cores", () => {
  const { answers } = cardOf(lowered());

  assert.deepEqual(answers, {
    more: {
      answer: "more",
      label: "More",
      name: "More cores for cargo",
      tooltip: "Grow to 8 cores as room allows, and stop resizing this run",
    },
    keep: {
      answer: "keep",
      label: "Keep",
      name: "Keep cargo at 8 cores",
      tooltip: "Go back to 8 cores as room allows, and stop resizing this run",
    },
    pin: {
      answer: "pin",
      label: "Pin 8 cores",
      name: "Pin cargo to 8 cores",
      tooltip: "Every run of this job reserves 8 cores and is never lowered",
    },
  });
});

test("More is hidden when the job holds the asked cores or none are recorded", () => {
  for (const edit of [
    (/** @type {any} */ lease) => (lease.asked_cores = 3.5),
    (/** @type {any} */ lease) => (lease.asked_cores = null),
  ]) {
    const answers = cardOf(lowered(edit)).answers;

    assert.ok(answers);
    assert.equal(answers.more, null);
    assert.equal(answers.pin.label, "Pin 3.5 cores");
    assert.equal(answers.keep.name, "Keep cargo at 8 cores");
  }
});

test("the name is the label without a process", () => {
  const answers = cardOf(lowered((_lease, json) => (json.active[0].process = null))).answers;

  assert.equal(answers?.keep.name, "Keep cargo build --release at 8 cores");
  assert.equal(answers?.more?.name, "More cores for cargo build --release");
});

test("without minimum cores the line shows but no strip", () => {
  const card = cardOf(lowered((lease) => (lease.min_cores = null)));

  assert.equal(card.detail, "Lowered 8 → 3.5 cores · used ~2.6");
  assert.equal(card.answers, null);
});

test("a benchmark has neither line nor strip", () => {
  /** @type {any} */
  const json = stateJson({ bench: "run" });
  const lease = json.active[0].lease;
  Object.assign(lease, { asked_cores: 8, min_cores: 4 });
  lease.resizes = [
    { at_ms: NOW_MS - 120_000, from_cores: 8, to_cores: 4, cause: "measured_below" },
  ];

  const card = cardOf(decodeState(json));

  assert.equal(card.answers, null);
  assert.notEqual(card.icon, "resize");
  assert.ok(!card.detail.includes("Lowered"));
});

test("last known state shows the old line, no strip and ignores answers", () => {
  const snapshot = panelSnapshot("stopped", lowered(), {
    answers: new Map([[CARGO, SENDING]]),
  });
  const card = snapshot.groups.flatMap((group) => group.jobs)[0]?.card;

  assert.ok(card?.detail.includes("was at"));
  assert.equal(card?.answers, null);
  assert.equal(card?.icon, "none");
});

test("a Kill that is confirming keeps its own line", () => {
  /** @type {StopView} */
  const confirming = {
    kind: "kill",
    phase: "confirming",
    secondsLeft: 3,
    message: "",
    endedAtMs: null,
  };

  const card = cardOf(lowered(), confirming);

  assert.equal(card.detail, "Stops cargo and its child processes");
  assert.equal(card.action, "confirm");
  assert.equal(card.answers, null);
  assert.equal(card.icon, "none");
});

test("sending hides the strip and the Kill button", () => {
  const card = cardOf(lowered(), null, SENDING);

  assert.equal(card.detail, "Answering…");
  assert.equal(card.detailTooltip, "");
  assert.equal(card.answers, null);
  assert.equal(card.action, "none");
  assert.equal(card.actionName, "");
  assert.equal(card.detailIsDanger, false);
  assert.equal(card.icon, "resize");
});

test("a failed answer says why in red and brings the strip back", () => {
  const why = "lease 1 already holds 8 cores; ask for more than that";

  const card = cardOf(lowered(), null, { phase: "failed", message: why });

  assert.equal(card.detail, `Not answered: ${why}`);
  assert.equal(card.detailTooltip, `Not answered: ${why}`);
  assert.equal(card.detailIsDanger, true);
  assert.equal(card.announcement, `cargo not answered: ${why}`);
  assert.ok(card.answers);
  assert.equal(card.action, "kill");
});

test("a resize line reads in full for a screen reader", () => {
  const snapshot = panelSnapshot("running", lowered(), { nowMs: NOW_MS });
  const row = snapshot.groups.flatMap((group) => group.jobs)[0];
  assert.ok(row);

  assert.equal(
    detailText(row),
    `Lowered 8 → 3.5 cores · used ~2.6, ${RESERVATION}, Lowered by allotd 2 min ago`,
  );
});

/**
 * @returns {JobAnswers} A tracker that has seen the lowered cargo job.
 */
function observed() {
  const answers = new JobAnswers();
  answers.observe(lowered());
  return answers;
}

/** @type {AnswerResult} */
const REFUSED = { answered: false, cores: null, text: "no room" };

test("a press starts one answer at a time", () => {
  const answers = observed();

  assert.equal(answers.press(CARGO, "keep"), true);
  assert.equal(answers.isSending(CARGO), true);
  assert.deepEqual(answers.views.get(CARGO), { phase: "sending", message: "" });
  assert.equal(answers.press(CARGO, "pin"), false, "a second press is ignored");
  assert.equal(answers.press(999, "keep"), false, "an unknown job");
});

test("a refusal holds until the next answer, and the card announces it", () => {
  const answers = observed();
  answers.press(CARGO, "more");

  assert.equal(answers.finished(CARGO, REFUSED), null);

  assert.deepEqual(answers.views.get(CARGO), { phase: "failed", message: "no room" });
  assert.equal(answers.isSending(CARGO), false);
  assert.equal(answers.press(CARGO, "keep"), true);
  assert.equal(answers.views.get(CARGO)?.phase, "sending");
});

test("an answer that goes through leaves no state and is announced", () => {
  const spoken = {
    keep: "cargo kept at 6 cores",
    pin: "cargo pinned to 6 cores",
    more: "cargo grew to 6 cores",
  };
  for (const [answer, text] of Object.entries(spoken)) {
    const answers = observed();
    answers.press(CARGO, /** @type {"keep" | "pin" | "more"} */ (answer));

    assert.equal(answers.finished(CARGO, { answered: true, cores: 6, text: "" }), text);
    assert.equal(answers.views.size, 0);
  }
});

test("an answer for a job that left is dropped, refused or not", () => {
  const answers = observed();
  answers.press(CARGO, "keep");

  answers.observe(decodeState(stateJson({ run: ["py"] })));

  assert.equal(answers.views.size, 0);
  assert.equal(answers.finished(CARGO, { answered: true, cores: 6, text: "" }), null);
});

/** Answers every answer as given and records them. */
class FakeAnswerer {
  /** @type {string[]} */
  calls = [];

  /** @param {AnswerResult} result */
  constructor(result) {
    this.result = result;
  }

  /**
   * @param {number} lease
   * @param {string} answer
   */
  answer = async (lease, answer) => {
    this.calls.push(`${answer} ${lease}`);
    return this.result;
  };
}

/**
 * A model that has seen the lowered cargo job, with an answerer.
 *
 * @param {AnswerResult} result
 */
function answeringModel(result) {
  const model = new PopupModel(() => 1000);
  const answerer = new FakeAnswerer(result);
  model.answerer = answerer;
  const state = lowered();
  model.apply({ status: "running", state, version: null, detail: null }, state);
  return { model, answerer };
}

/** @param {PopupModel} model */
function cargoCard(model) {
  const row = model.snapshot.groups.flatMap((group) => group.jobs).find((job) => job.id === CARGO);
  assert.ok(row);
  return row.card;
}

test("a model sends the answer, shows Answering…, then drops the state and polls", async () => {
  const { model, answerer } = answeringModel({ answered: true, cores: 8, text: "" });
  /** @type {string[]} */
  const events = [];
  model.onAnnounce = (text) => events.push(text);
  model.onAnswerDone = (lease, answer) => events.push(`done ${answer} ${lease}`);

  const request = model.pressAnswer(CARGO, "more");

  assert.ok(request);
  assert.equal(cargoCard(model).detail, "Answering…");
  assert.equal(cargoCard(model).action, "none");
  assert.equal(model.pressKill(CARGO), null, "no Kill while an answer is on its way");
  await request;

  assert.deepEqual(answerer.calls, [`more ${CARGO}`]);
  assert.deepEqual(events, ["cargo grew to 8 cores", `done more ${CARGO}`]);
  assert.equal(cargoCard(model).detail, "Lowered 8 → 3.5 cores · used ~2.6");
  assert.ok(cargoCard(model).answers);
});

test("a refused answer shows why and its announcement comes from the card", async () => {
  const { model } = answeringModel({
    answered: false,
    cores: null,
    text: "the service is not running",
  });
  /** @type {string[]} */
  const spoken = [];
  model.onAnnounce = (text) => spoken.push(text);

  await model.pressAnswer(CARGO, "keep");

  const card = cargoCard(model);
  assert.equal(card.detail, "Not answered: the service is not running");
  assert.equal(card.announcement, "cargo not answered: the service is not running");
  assert.ok(card.answers);
  assert.deepEqual(spoken, []);
});

test("a refusal holds through polls and goes when the job leaves", async () => {
  const { model } = answeringModel({ answered: false, cores: null, text: "no room" });
  await model.pressAnswer(CARGO, "keep");
  const again = lowered();

  model.apply({ status: "running", state: again, version: null, detail: null }, again);
  assert.equal(cargoCard(model).detail, "Not answered: no room");

  const gone = decodeState(stateJson({ run: ["py"] }));
  model.apply({ status: "running", state: gone, version: null, detail: null }, gone);
  model.apply({ status: "running", state: again, version: null, detail: null }, again);
  assert.equal(cargoCard(model).detail, "Lowered 8 → 3.5 cores · used ~2.6");
});

test("a Kill under way blocks an answer, and an answer without an answerer does nothing", () => {
  const { model, answerer } = answeringModel({ answered: true, cores: 8, text: "" });

  model.pressKill(CARGO);
  assert.equal(model.pressAnswer(CARGO, "keep"), null);
  assert.deepEqual(answerer.calls, []);

  model.answerer = null;
  model.cancelConfirms();
  assert.equal(model.pressAnswer(CARGO, "keep"), null);
  assert.equal(cargoCard(model).detail, "Lowered 8 → 3.5 cores · used ~2.6");
});
