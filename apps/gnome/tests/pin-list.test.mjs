import assert from "node:assert/strict";
import { test } from "node:test";

import {
  NO_PINS_TEXT,
  NumberModel,
  PinListModel,
  issueText,
} from "../allot@mehran.tech/lib/setting-values.js";
import { pageSections } from "../allot@mehran.tech/lib/settings-window.js";
import { as, failure, fire, fixtureState, loaded, setValue } from "./settings-support.mjs";

/** @param {number} value */
const plain = (value) => String(value);

const JOB = "cargo test --workspace|e:\\work\\app";

test("the fixture's pin loads with its command, project and cores", async () => {
  const { session } = await loaded();
  const pins = as(session.setting("resize.pins"), PinListModel);

  assert.equal(pins.label, "Pinned jobs");
  assert.equal(pins.rows.length, 1);
  const [row] = pins.rows;
  assert.equal(row?.job, JOB);
  assert.equal(row?.command, "cargo test --workspace");
  assert.equal(row?.project, "app");
  assert.equal(row?.cores.value, 6);
  assert.equal(row?.removeName, "Unpin cargo test --workspace");
  assert.equal(pins.canReset, false);
});

test("a job without a working directory has no project, and the last bar splits", async () => {
  const state = fixtureState((json) => {
    setValue(json, "resize.pins", [
      { job: "make", cores: 2 },
      { job: "a|b|c:\\x\\proj", cores: 1.5 },
      { job: "tool|", cores: 3 },
    ]);
  });
  const { session } = await loaded({ state });
  const rows = as(session.setting("resize.pins"), PinListModel).rows;

  assert.deepEqual(
    rows.map((row) => [row.command, row.project]),
    [["make", ""], ["a|b", "proj"], ["tool", ""]],
  );
});

test("the pin list is the last part of the Resize group, as a card of its own", async () => {
  const { session } = await loaded();
  const page = session.pages.find((candidate) => candidate.spec.id === "admission");
  const sections = pageSections(page ?? session.pages[0]).map((section) => section.kind);

  assert.deepEqual(sections.slice(-3), ["settings", "pins", "reset"]);
});

test("editing the cores saves the whole list and keeps the pin's RAM", async () => {
  const state = fixtureState((json) => {
    setValue(json, "resize.pins", [{ job: JOB, cores: 6, ram_mb: 6144 }]);
  });
  const { session, client, timers } = await loaded({ state });
  const pins = as(session.setting("resize.pins"), PinListModel);

  pins.rows[0]?.cores.commit(4);
  await fire(timers);

  assert.deepEqual(client.patches[0]?.changes, [
    { kind: "set_pins", pins: [{ job: JOB, cores: 4, ram_mb: 6144 }] },
  ]);
  assert.equal(pins.dirty, false);
});

test("a bad cores value shows the issue and sends nothing", async () => {
  const { session, client, timers } = await loaded();
  const pins = as(session.setting("resize.pins"), PinListModel);

  pins.rows[0]?.cores.commit(0);
  await fire(timers);

  const issue = pins.rows[0]?.cores.issue ?? { kind: "blank" };
  assert.equal(issueText(issue, plain), "Enter a number above 0.");
  assert.deepEqual(pins.value, [{ job: JOB, cores: 6, ram_mb: null }]);
  assert.equal(client.patches.length, 0);
  pins.rows[0]?.cores.commit(6);
  assert.equal(pins.rows[0]?.cores.issue, null);
  assert.equal(session.saveStatus.kind, "saved");
});

test("removing a pin saves at once, and the empty list says how to pin", async () => {
  const { session, client, timers } = await loaded();
  const pins = as(session.setting("resize.pins"), PinListModel);

  pins.remove(0);
  assert.equal(pins.rows.length, 0);
  await fire(timers);

  assert.deepEqual(client.patches[0]?.changes, [{ kind: "set_pins", pins: [] }]);
  assert.equal(NO_PINS_TEXT, "No job is pinned. Answer a resize with Pin, or run allot pins set.");
});

test("a refused save shows allotd's reason on the list and keeps the value", async () => {
  const { session, client, timers } = await loaded();
  const pins = as(session.setting("resize.pins"), PinListModel);
  const problem = { key: "resize.pins[0].cores", message: "must be above 0" };
  client.writes.push(failure("invalid", { problems: [problem] }));

  pins.rows[0]?.cores.commit(2);
  await fire(timers);

  assert.deepEqual(pins.issue, {
    kind: "service",
    message: "Pin 1: Cores must be above 0",
  });
  assert.equal(pins.value[0]?.cores, 2);
});

test("a refresh keeps the rows while the pins are the same", async () => {
  const { session } = await loaded();
  const pins = as(session.setting("resize.pins"), PinListModel);
  const rows = pins.rows;

  await session.refresh();
  assert.equal(pins.rows, rows);

  pins.load([{ job: JOB, cores: 8 }]);
  assert.notEqual(pins.rows, rows);
  assert.equal(pins.rows[0]?.cores.value, 8);
  as(pins.rows[0]?.cores, NumberModel);
});

test("an unknown control kind and value kind leave every other setting loaded", async () => {
  const state = fixtureState((json) => {
    const resize = json.spec.pages[0].groups.find(
      (/** @type {{ id: string }} */ group) => group.id === "resize",
    );
    resize.settings.push({
      key: "resize.future",
      label: "Future",
      help: "A kind this panel does not know.",
      control: { kind: "dial", stops: 3 },
      advanced: false,
      needs_restart: false,
      platforms: [],
    });
    json.values.push({ kind: "dial_value", key: "resize.future", value: 2 });
    json.values.push({ kind: "gauge_value", key: "resize.margin_pct", value: 1 });
  });
  const { session } = await loaded({ state });

  assert.equal(session.status, "ready");
  assert.equal(session.setting("resize.future"), undefined);
  as(session.setting("resize.pins"), PinListModel);
  as(session.setting("admission.headroom_pct"), NumberModel);
});
