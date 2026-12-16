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
  lease.asked_ram_mb = 4096;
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
 * The lease holding `to` MB of RAM, which its only resize also changed from `from`.
 *
 * @param {number} from
 * @param {number} to
 * @param {number | null} peak
 * @param {object} [fields] Other fields of the resize.
 * @returns {(lease: any) => void}
 */
function ramResizedAs(from, to, peak, fields = {}) {
  return (lease) => {
    lease.profile.ram_mb = to;
    resizedAs({ from_ram_mb: from, to_ram_mb: to, measured_ram_mb: peak, ...fields })(lease);
  };
}

// The fields of a resize that left the cores alone.
const SAME_CORES = { from_cores: 8, to_cores: 8, measured_cores: null };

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

  assert.equal(card.detail, "Kept at 3.5 cores · 4 GB");
  assert.equal(card.detailTooltip, `${RESERVATION}\nallotd no longer resizes this run`);
  assert.equal(card.icon, "resize");
  assert.equal(card.answers, null);
});

test("a pinned run reads Pinned and says every run reserves it", () => {
  const card = cardOf(lowered((lease) => (lease.resize_hold = "pinned")));

  assert.equal(card.detail, "Pinned at 3.5 cores · 4 GB");
  assert.equal(
    card.detailTooltip,
    `${RESERVATION}\nEvery run of this job reserves its pinned size`,
  );
  assert.equal(card.answers, null);
});

test("one core reads singular", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.profile.cores = 1;
      lease.resize_hold = "pinned";
    }),
  );

  assert.equal(card.detail, "Pinned at 1 core · 4 GB");
});

test("a hold without a resize still shows", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.resize_hold = "pinned";
      lease.resizes = [];
    }),
  );

  assert.equal(card.detail, "Pinned at 3.5 cores · 4 GB");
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

test("a resize of RAM alone names only RAM", () => {
  /** @type {[string, number, number, number | null, string][]} */
  const cases = [
    ["measured_above", 2048, 4096, 3482, "Raised 2 → 4 GB · used up to 3.4"],
    ["measured_below", 4096, 2048, 922, "Lowered 4 → 2 GB · used up to 0.9"],
    ["measured_above", 2048, 4096, null, "Raised 2 → 4 GB"],
    ["asked_more", 2048, 4096, null, "Resized 2 → 4 GB"],
  ];
  for (const [cause, from, to, peak, expected] of cases) {
    const card = cardOf(lowered(ramResizedAs(from, to, peak, { ...SAME_CORES, cause })));

    assert.equal(card.detail, expected);
    assert.ok(card.detailTooltip.endsWith(`\n${expected.split(" ")[0]} by allotd 2 min ago`));
  }
});

test("cores and RAM going different ways each take their verb", () => {
  const down = cardOf(lowered(ramResizedAs(2048, 4096, 3482, { cause: "measured_above" })));
  const up = cardOf(
    lowered(
      ramResizedAs(4096, 2048, 1229, {
        cause: "measured_above",
        from_cores: 4,
        to_cores: 6,
        measured_cores: 6.4,
      }),
    ),
  );

  assert.equal(down.detail, "Lowered 8 → 3.5 cores · raised 2 → 4 GB");
  assert.equal(
    down.detailTooltip,
    `${RESERVATION}\nResized by allotd 2 min ago` +
      "\nUsed about 2.6 cores and up to 3.4 GB of RAM",
  );
  assert.equal(up.detail, "Raised 4 → 6 cores · lowered 4 → 2 GB");
});

test("cores and RAM going the same way share the verb", () => {
  const card = cardOf(lowered(ramResizedAs(4096, 2048, 1229, { measured_cores: null })));

  assert.equal(card.detail, "Lowered 8 → 3.5 cores · 4 → 2 GB");
  assert.ok(
    card.detailTooltip.endsWith("\nLowered by allotd 2 min ago\nUsed up to 1.2 GB of RAM"),
  );
});

test("an answer that changed both is plainly resized", () => {
  const card = cardOf(
    lowered(ramResizedAs(2048, 4096, null, { cause: "asked_more", from_cores: 4, to_cores: 8 })),
  );

  assert.equal(card.detail, "Resized 4 → 8 cores · 2 → 4 GB");
  assert.ok(card.detailTooltip.endsWith("\nResized by allotd 2 min ago"));
});

test("a run short of both leaves the PID to the tooltip", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.resizes = [];
      lease.profile.ram_mb = 2048;
    }),
  );

  assert.equal(card.detail, "cargo · 3.5 of 8 cores · 2 of 4 GB");
  assert.equal(card.detailTooltip, "cargo 18244 · 3.5 of 8 cores · 2 of 4 GB");
});

test("a run short of RAM alone keeps the PID", () => {
  const card = cardOf(
    lowered((lease) => {
      lease.resizes = [];
      Object.assign(lease.profile, { cores: 8, ram_mb: 2048 });
    }),
  );

  assert.equal(card.detail, "cargo 18244 · 8 cores · 2 of 4 GB");
});

test("a measured resize offers More, Keep and Pin by the asked size", () => {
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
      label: "Pin 8 cores · 4 GB",
      name: "Pin cargo to 8 cores and 4 GB of RAM",
      tooltip: "Every run of this job reserves 8 cores and 4 GB of RAM and is never lowered",
    },
  });
});

test("More shows when only RAM is short, and Keep names only what changed", () => {
  const answers = cardOf(
    lowered((lease) => {
      ramResizedAs(1024, 2048, 2000, { ...SAME_CORES, cause: "measured_above" })(lease);
      lease.profile.cores = 8;
    }),
  ).answers;

  assert.deepEqual(answers?.more, {
    answer: "more",
    label: "More",
    name: "More RAM for cargo",
    tooltip: "Grow to 4 GB of RAM as room allows, and stop resizing this run",
  });
  assert.equal(answers?.keep.name, "Keep cargo at 1 GB of RAM");
  assert.equal(
    answers?.keep.tooltip,
    "Go back to 1 GB of RAM as room allows, and stop resizing this run",
  );
  assert.equal(answers?.pin.label, "Pin 8 cores · 4 GB");
});

test("More and Keep name both when both changed and are short", () => {
  const answers = cardOf(lowered(ramResizedAs(4096, 2048, 1229))).answers;

  assert.equal(answers?.more?.name, "More cores and RAM for cargo");
  assert.equal(
    answers?.more?.tooltip,
    "Grow to 8 cores and 4 GB of RAM as room allows, and stop resizing this run",
  );
  assert.equal(answers?.keep.name, "Keep cargo at 8 cores and 4 GB of RAM");
});

test("a lease without asked RAM asks for what it holds", () => {
  const answers = cardOf(
    lowered((lease) => {
      ramResizedAs(1024, 2048, 2000, { ...SAME_CORES, cause: "measured_above" })(lease);
      lease.profile.cores = 8;
      lease.asked_ram_mb = null;
    }),
  ).answers;

  assert.ok(answers);
  assert.equal(answers.more, null);
  assert.equal(answers.pin.label, "Pin 8 cores · 2 GB");
});

test("a lease without RAM names cores only", () => {
  /** @param {any} lease */
  const withoutRam = (lease) => {
    lease.profile.ram_mb = 0;
    lease.asked_ram_mb = null;
  };
  const held = cardOf(
    lowered((lease) => {
      withoutRam(lease);
      lease.resize_hold = "held";
    }),
  );

  assert.equal(cardOf(lowered(withoutRam)).answers?.pin.label, "Pin 8 cores");
  assert.equal(held.detail, "Kept at 3.5 cores");
});

test("More is hidden when the job holds the asked cores or none are recorded", () => {
  for (const edit of [
    (/** @type {any} */ lease) => (lease.asked_cores = 3.5),
    (/** @type {any} */ lease) => (lease.asked_cores = null),
  ]) {
    const answers = cardOf(lowered(edit)).answers;

    assert.ok(answers);
    assert.equal(answers.more, null);
    assert.equal(answers.pin.label, "Pin 3.5 cores · 4 GB");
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

test("a resize of both reads its use too for a screen reader", () => {
  const state = lowered(ramResizedAs(2048, 4096, 3482, { cause: "measured_above" }));
  const row = panelSnapshot("running", state, { nowMs: NOW_MS }).groups.flatMap(
    (group) => group.jobs,
  )[0];
  assert.ok(row);

  assert.equal(
    detailText(row),
    `Lowered 8 → 3.5 cores · raised 2 → 4 GB, ${RESERVATION}, Resized by allotd 2 min ago, ` +
      "Used about 2.6 cores and up to 3.4 GB of RAM",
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
const REFUSED = { answered: false, cores: null, ramMb: null, text: "no room" };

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
    keep: "cargo kept at 6 cores and 2 GB of RAM",
    pin: "cargo pinned to 6 cores and 2 GB of RAM",
    more: "cargo grew to 6 cores and 2 GB of RAM",
  };
  for (const [answer, text] of Object.entries(spoken)) {
    const answers = observed();
    answers.press(CARGO, /** @type {"keep" | "pin" | "more"} */ (answer));

    const taken = { answered: true, cores: 6, ramMb: 2048, text: "" };
    assert.equal(answers.finished(CARGO, taken), text);
    assert.equal(answers.views.size, 0);
  }
});

test("an answer for a job that left is dropped, refused or not", () => {
  const answers = observed();
  answers.press(CARGO, "keep");

  answers.observe(decodeState(stateJson({ run: ["py"] })));

  assert.equal(answers.views.size, 0);
  assert.equal(answers.finished(CARGO, { answered: true, cores: 6, ramMb: 2048, text: "" }), null);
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
  const { model, answerer } = answeringModel({ answered: true, cores: 8, ramMb: 4096, text: "" });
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
  assert.deepEqual(events, ["cargo grew to 8 cores and 4 GB of RAM", `done more ${CARGO}`]);
  assert.equal(cargoCard(model).detail, "Lowered 8 → 3.5 cores · used ~2.6");
  assert.ok(cargoCard(model).answers);
});

test("a refused answer shows why and its announcement comes from the card", async () => {
  const { model } = answeringModel({
    answered: false,
    cores: null,
    ramMb: null,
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
  const { model } = answeringModel({ answered: false, cores: null, ramMb: null, text: "no room" });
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
  const { model, answerer } = answeringModel({ answered: true, cores: 8, ramMb: 4096, text: "" });

  model.pressKill(CARGO);
  assert.equal(model.pressAnswer(CARGO, "keep"), null);
  assert.deepEqual(answerer.calls, []);

  model.answerer = null;
  model.cancelConfirms();
  assert.equal(model.pressAnswer(CARGO, "keep"), null);
  assert.equal(cargoCard(model).detail, "Lowered 8 → 3.5 cores · used ~2.6");
});
