import assert from "node:assert/strict";
import { test } from "node:test";

import {
  NO_PINS_TEXT,
  NumberModel,
  PinListModel,
  PinRamModel,
  issueText,
} from "../allot@mehran.tech/lib/setting-values.js";
import { pinNumberLines } from "../allot@mehran.tech/lib/settings-editors.js";
import { pageSections } from "../allot@mehran.tech/lib/settings-window.js";
import { as, failure, fire, fixtureState, loaded, setValue } from "./settings-support.mjs";

/** @param {number} value */
const plain = (value) => String(value);

const JOB = "cargo test --workspace|e:\\work\\app";

/**
 * The fixture's settings with these pins.
 *
 * @param {{ job: string, cores: number, ram_mb?: number }[]} pins
 * @param {(json: any) => void} [edit]
 */
async function pinned(pins, edit = () => {}) {
  const state = fixtureState((json) => {
    setValue(json, "resize.pins", pins);
    edit(json);
  });
  const harness = await loaded({ state });
  return { ...harness, pins: as(harness.session.setting("resize.pins"), PinListModel) };
}

/**
 * @param {PinListModel} pins
 * @param {number} [index]
 * @returns {PinRamModel}
 */
function ramOf(pins, index = 0) {
  const ram = pins.rows[index]?.ram;
  assert.ok(ram instanceof PinRamModel);
  return ram;
}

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

test("a pin's RAM shows in its best unit, and an empty one in GB", async () => {
  const { pins } = await pinned([
    { job: "a|", cores: 2, ram_mb: 6144 },
    { job: "b|", cores: 2, ram_mb: 1500 },
    { job: "c|", cores: 2 },
  ]);

  assert.deepEqual(
    pins.rows.map((row) => [row.ram?.shown, row.ram?.unit.name, row.ram?.decimals]),
    [[6, "GB", 2], [1500, "MB", 0], [null, "GB", 2]],
  );
});

test("editing the RAM saves the whole list and keeps the cores", async () => {
  const { pins, client, timers } = await pinned([
    { job: "a|", cores: 2, ram_mb: 1024 },
    { job: "b|", cores: 4 },
  ]);

  ramOf(pins, 1).commit(4);
  await fire(timers);

  assert.deepEqual(client.patches[0]?.changes, [
    {
      kind: "set_pins",
      pins: [
        { job: "a|", cores: 2, ram_mb: 1024 },
        { job: "b|", cores: 4, ram_mb: 4096 },
      ],
    },
  ]);
});

test("0, the empty RAM box, pins the cores only", async () => {
  const { pins, client, timers } = await pinned([{ job: "a|", cores: 2, ram_mb: 4096 }]);

  ramOf(pins).commit(0);
  await fire(timers);

  assert.deepEqual(client.patches[0]?.changes, [
    { kind: "set_pins", pins: [{ job: "a|", cores: 2, ram_mb: null }] },
  ]);
});

test("an empty RAM box left empty sends nothing", async () => {
  const { session, pins, client, timers } = await pinned([{ job: "a|", cores: 2 }]);

  ramOf(pins).commit(0);
  await fire(timers);

  assert.equal(pins.dirty, false);
  assert.equal(client.patches.length, 0);
  assert.equal(session.saveStatus.kind, "saved");
});

test("a bad RAM value shows its issue on the RAM and sends nothing until emptied", async () => {
  const { pins, client, timers } = await pinned([{ job: "a|", cores: 2 }]);

  ramOf(pins).commit(-1);
  await fire(timers);
  assert.equal(pinNumberLines(ramOf(pins), plain).issue, "Enter a number above 0.");
  assert.equal(pins.rows[0]?.cores.issue, null);
  assert.equal(pins.value[0]?.ram_mb, null);

  ramOf(pins).commit(0);
  await fire(timers);
  assert.equal(ramOf(pins).issue, null);
  assert.equal(client.patches.length, 0);
});

test("a RAM box that reads back its own rounded number is no edit", async () => {
  const { pins, client, timers } = await pinned([{ job: "a|", cores: 2, ram_mb: 5533 }]);
  const ram = ramOf(pins);
  ram.setUnit("GB");

  ram.commit(5.4);
  await fire(timers);
  assert.equal(ram.value, 5533);
  assert.equal(client.patches.length, 0);

  ram.commit(5.5);
  assert.equal(ram.value, 5632);
});

test("RAM changed elsewhere builds the rows again", async () => {
  const { pins } = await pinned([{ job: "a|", cores: 2, ram_mb: 4096 }]);
  const rows = pins.rows;

  pins.load([{ job: "a|", cores: 2, ram_mb: 2048 }]);

  assert.notEqual(pins.rows, rows);
  assert.equal(ramOf(pins).shown, 2);
});

test("an older allotd without a RAM field shows no RAM box and keeps the RAM", async () => {
  const { pins } = await pinned([{ job: "a|", cores: 2, ram_mb: 4096 }], (json) => {
    const list = json.spec.pages
      .flatMap((/** @type {any} */ page) => page.groups)
      .flatMap((/** @type {any} */ group) => group.settings)
      .find((/** @type {any} */ setting) => setting.key === "resize.pins");
    list.control.fields = list.control.fields.filter(
      (/** @type {any} */ field) => field.key !== "ram_mb",
    );
  });

  assert.equal(pins.rows[0]?.ram, null);
  pins.rows[0]?.cores.commit(4);
  assert.deepEqual(pins.value, [{ job: "a|", cores: 4, ram_mb: 4096 }]);
});

test("after a save, undo keeps the saved numbers and a picked unit stays", async () => {
  const { session, pins, client, timers } = await pinned([{ job: "a|", cores: 2 }]);
  const ram = ramOf(pins);
  ram.commit(4);
  pins.rows[0]?.cores.commit(3);
  client.state = fixtureState((json) => {
    setValue(json, "resize.pins", [{ job: "a|", cores: 3, ram_mb: 4096 }]);
  });
  await fire(timers);

  assert.equal(ramOf(pins), ram, "the rows stay, and with them the focus");
  assert.equal(ram.dirty, false);
  assert.equal(pins.rows[0]?.cores.dirty, false);
  ram.undo();
  assert.equal(ram.value, 4096);

  ram.setUnit("MB");
  await session.refresh();
  assert.equal(ram.unit.name, "MB");
});

test("a pin's boxes are named for their command, and an empty RAM box says so", async () => {
  const { pins } = await pinned([{ job: JOB, cores: 6 }]);
  const row = pins.rows[0];
  assert.ok(row);
  const ram = ramOf(pins);

  assert.equal(row.nameOf(row.cores), "Cores for cargo test --workspace");
  assert.equal(row.nameOf(ram), "RAM for cargo test --workspace");
  assert.equal(pinNumberLines(row.cores, plain).note, "");
  const { note, description } = pinNumberLines(ram, plain);
  assert.equal(note, "Empty: pins the cores only");
  assert.ok(description.includes(ram.spec.help));
  assert.ok(description.includes(note));
  ram.commit(4);
  assert.equal(pinNumberLines(ram, plain).note, "");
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
  assert.equal(
    pins.describeProblem("resize.pins[0].ram_mb", "must be above 0"),
    "Pin 1: RAM must be above 0",
  );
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
