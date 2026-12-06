import assert from "node:assert/strict";
import { test } from "node:test";

import { decodeUiState } from "../allot@mehran.tech/contract.g.mjs";
import { NotificationRules } from "../allot@mehran.tech/lib/notification-rules.js";
import { defaultSettings } from "../allot@mehran.tech/lib/settings.js";
import { panelSnapshot } from "../allot@mehran.tech/lib/snapshot.js";
import { fixtureState, fixtureText } from "./support.mjs";

/** @import { UiState } from "../allot@mehran.tech/contract.g.mjs" */
/** @import { NotificationToggles } from "../allot@mehran.tech/lib/settings.js" */
/** @import { NotificationUpdate } from "../allot@mehran.tech/lib/notification-rules.js" */

const TRAINER_DETAILS =
  "b81d44f0 · ml-trainer · about 3.5 cores for 4 min · python.exe · Claude was told";
const IDLE_DETAILS = "7c19e2aa · about 2.3 cores for 1 min · Claude not told yet";

/**
 * The unleased fixture, changed as parsed JSON before it is decoded like a real poll.
 *
 * @param {(json: any) => void} [change]
 * @returns {UiState}
 */
function unleased(change = () => {}) {
  const json = JSON.parse(fixtureText("ui-state-unleased.json"));
  change(json);
  return decodeUiState(json);
}

/**
 * @param {Partial<NotificationToggles>} toggles
 * @returns {(state: UiState | null) => NotificationUpdate}
 */
function rules(toggles) {
  const observed = new NotificationRules(() => 1000);
  const all = { ...defaultSettings().notifications, ...toggles };
  return (state) =>
    observed.observe({
      status: "running",
      live: state,
      lastKnown: state,
      toggles: all,
      popupOpen: false,
    });
}

test("the No lease line lists every session working with no lease", () => {
  const snapshot = panelSnapshot("running", fixtureState("unleased"));

  assert.deepEqual(snapshot.unleased, {
    label: "No lease · 2",
    ids: "b81d44f0  7c19e2aa",
    usage: "",
    details: [TRAINER_DETAILS, IDLE_DETAILS],
  });
  // The third session runs a job, and the other two are not idle.
  assert.equal(snapshot.idle, null);
});

test("a single session working with no lease shows its usage and leaves the idle line", () => {
  const state = unleased((json) => {
    json.sessions[2].unleased = null;
  });
  const snapshot = panelSnapshot("running", state);

  assert.deepEqual(snapshot.unleased, {
    label: "No lease · 1",
    ids: "b81d44f0",
    usage: "3.3 cores · 5.0 GB",
    details: [TRAINER_DETAILS],
  });
  assert.deepEqual(snapshot.idle, {
    label: "Idle · 1",
    ids: "7c19e2aa",
    usage: "2.5 cores · 0.8 GB",
  });
});

test("no session working with no lease shows no line", () => {
  assert.equal(panelSnapshot("running", fixtureState("busy")).unleased, null);
  assert.equal(panelSnapshot("running", null).unleased, null);
});

test("last known state keeps the line, timed at its own moment", () => {
  const snapshot = panelSnapshot("stopped", fixtureState("unleased"), { nowMs: 0 });

  assert.deepEqual(snapshot.unleased?.details, [TRAINER_DETAILS, IDLE_DETAILS]);
});

test("the strip says why a session's measurement may be incomplete", () => {
  const snapshot = panelSnapshot("running", fixtureState("unleased"));
  const [row] = snapshot.groups.flatMap((group) => group.jobs);

  assert.equal(
    row?.session.gaps,
    "Measurement may be incomplete: pwsh.exe left the session's job, so what it starts is " +
      "missed; wsl.exe may run work outside the session",
  );
});

test("gap texts drop duplicates and name no process when allotd gives none", () => {
  const state = unleased((json) => {
    json.sessions[0].gaps = [
      { cause: "no_holder_job" },
      { cause: "left_job" },
      { cause: "launcher" },
      { cause: "launcher" },
      { cause: "teleport", pid: 5 },
    ];
  });
  const [row] = panelSnapshot("running", state).groups.flatMap((group) => group.jobs);

  assert.equal(
    row?.session.gaps,
    "Measurement may be incomplete: the session is not in a job, so work that leaves its tree " +
      "is missed; a process left the session's job, so what it starts is missed; a launcher " +
      "may run work outside the session; allotd reports a cause this panel does not know",
  );
});

test("kinds and causes from a newer allotd decode as unknown", () => {
  const text = fixtureText("ui-state-unleased.json")
    .replaceAll('"unleased_load"', '"rescheduled"')
    .replaceAll('"launcher"', '"teleport"');
  const state = decodeUiState(JSON.parse(text));

  assert.deepEqual(
    state.session_notices.map((notice) => notice.kind),
    ["unknown", "unknown"],
  );
  assert.equal(state.sessions[0]?.gaps[1]?.cause, "unknown");
});

test("work with no lease notifies once per notice, oldest first, after the baseline", () => {
  const observe = rules({ unleased_load: true });
  const withoutNotices = unleased((json) => {
    json.session_notices = [];
  });

  assert.deepEqual(observe(withoutNotices).show, []);
  const update = observe(fixtureState("unleased"));
  assert.deepEqual(update.show, [
    {
      kind: "unleased-load",
      tag: "unleased-22",
      title: "b81d44f0 is busy with no lease",
      body: "About 3.5 cores for 1 min · python.exe · ml-trainer",
      buttons: [],
      target: null,
    },
    {
      kind: "unleased-load",
      tag: "unleased-23",
      title: "7c19e2aa is busy with no lease",
      body: "About 2.3 cores for 1 min",
      buttons: [],
      target: null,
    },
  ]);
  assert.deepEqual(observe(fixtureState("unleased")).show, []);
});

test("work with no lease is off by default and the baseline never notifies", () => {
  assert.equal(defaultSettings().notifications.unleased_load, false);

  const off = rules({});
  off(unleased((json) => (json.session_notices = [])));
  assert.deepEqual(off(fixtureState("unleased")).show, []);

  const baseline = rules({ unleased_load: true });
  assert.deepEqual(baseline(fixtureState("unleased")).show, []);
  assert.deepEqual(baseline(fixtureState("unleased")).show, []);
});

test("a notice of a kind this panel does not know never notifies", () => {
  const observe = rules({ unleased_load: true });
  observe(unleased((json) => (json.session_notices = [])));
  const newer = decodeUiState(
    JSON.parse(
      fixtureText("ui-state-unleased.json").replaceAll('"unleased_load"', '"rescheduled"'),
    ),
  );

  assert.deepEqual(observe(newer).show, []);
});
