// A job card's links through the widget: the window the command brings forward, the check that the
// job's process still runs, and the folder.

import assert from "node:assert/strict";
import { test } from "node:test";

import { FakeTimers, active, buildState, session, settle } from "../../gnome/tests/support.mjs";
import { fakeHost } from "./support.mjs";

/** @import { TaskWindow } from "../src/app-links.js" */

const SESSION = "a1b2c3d4-0000-4000-8000-000000000001";
const HOLDER_RUNS = "test -e '/proc/100'";
const FOLDER = "/home/user/work/app";
const FOLDER_EXISTS = `test -e '${FOLDER}'`;
const YES = { "exit code": 0, stdout: "" };
const CHAIN = [
  { pid: 100, start_time: 1, name: "claude", exe: "/usr/bin/claude" },
  { pid: 50, start_time: 1, name: "konsole", exe: "/usr/bin/konsole" },
];

/**
 * @param {number} row
 * @param {Partial<TaskWindow>} [fields]
 * @returns {TaskWindow}
 */
function konsole(row, fields = {}) {
  return { row, pid: 50, title: "bash", app: "Konsole", lastActivated: 0, stacking: 0, ...fields };
}

/**
 * An open widget with one job whose terminal owns the given windows.
 *
 * @param {object} [options]
 * @param {TaskWindow[]} [options.windows]
 * @param {Record<string, { "exit code": number, stdout: string }>} [options.answers]
 * @param {boolean} [options.openFails]
 */
async function opened(options = {}) {
  const state = buildState({
    sessions: [{ ...session(SESSION), cwd_openable: true }],
    active: [{ ...active(1, SESSION), host_chain: CHAIN }],
  });
  const host = fakeHost({
    timers: new FakeTimers(),
    files: { "/home/user one/.allot/token": "t" },
    daemon: () => ({ status: 200, body: JSON.stringify(state) }),
    answers: options.answers ?? { [HOLDER_RUNS]: YES, [FOLDER_EXISTS]: YES },
    windows: options.windows ?? [konsole(0)],
    openFails: options.openFails === true,
  });
  host.widget.start();
  await settle();
  host.widget.setExpanded(true);
  await settle();
  return {
    ...host,
    job: () => /** @type {any} */ (host.shown.data["job:1"]).job,
  };
}

test("the command closes the popup, then brings the terminal's window forward", async () => {
  const { widget, desktop, commands } = await opened({
    windows: [konsole(0, { pid: 7 }), konsole(3)],
  });

  await widget.pressShow(1);

  assert.ok(commands.includes(HOLDER_RUNS));
  assert.deepEqual(desktop, ["collapse", "activate 3"]);
});

test("the window that names the folder wins, else the most recent one", async () => {
  const windows = [
    konsole(0, { lastActivated: 10 }),
    konsole(1, { lastActivated: 30 }),
    konsole(2, { lastActivated: 20 }),
  ];
  const { widget, desktop } = await opened({ windows });

  await widget.pressShow(1);
  assert.equal(desktop.at(-1), "activate 1");

  windows[0] = konsole(0, { lastActivated: 10, title: "app : bash" });
  await widget.pressShow(1);
  assert.equal(desktop.at(-1), "activate 0");
});

test("without activation times the topmost window counts as the most recent", async () => {
  const { widget, desktop } = await opened({
    windows: [konsole(0, { stacking: 1 }), konsole(1, { stacking: 5 })],
  });

  await widget.pressShow(1);

  assert.equal(desktop.at(-1), "activate 1");
});

test("Keep Open keeps the popup up", async () => {
  const { widget, desktop } = await opened();

  widget.toggleKeepOpen();
  await widget.pressShow(1);

  assert.deepEqual(desktop, ["activate 0"]);
});

test("a job that has just ended says so, raises nothing and turns plain", async () => {
  const { widget, desktop, job, announced } = await opened({ answers: {} });

  await widget.pressShow(1);

  assert.deepEqual(desktop, []);
  assert.equal(job().note, "Konsole is no longer running");
  assert.equal(job().links.command, false);
  assert.deepEqual(announced, ["Konsole is no longer running"]);
});

test("an app without a window says so and stays a link", async () => {
  const { widget, desktop, job } = await opened({ windows: [] });

  await widget.pressShow(1);

  assert.deepEqual(desktop, []);
  assert.equal(job().note, "The app has no window to show");
  assert.equal(job().links.command, true);
});

test("a widget removed during the check raises nothing", async () => {
  const { widget, desktop } = await opened();

  const press = widget.pressShow(1);
  widget.stop();
  await press;

  assert.deepEqual(desktop, []);
});

test("the project name opens its folder and closes the popup", async () => {
  const subject = await opened();

  subject.widget.pressOpenFolder(1);
  await settle();

  assert.deepEqual(subject.opened, [`file://${FOLDER}`]);
  assert.deepEqual(subject.desktop, ["collapse"]);
});

test("a folder that is gone, or that nothing opens, leaves a note", async () => {
  const gone = await opened({ answers: {} });
  gone.widget.pressOpenFolder(1);
  await settle();
  assert.deepEqual(gone.opened, []);
  assert.equal(gone.job().note, "The folder app no longer exists");

  const refused = await opened({ openFails: true });
  refused.widget.pressOpenFolder(1);
  await settle();
  assert.equal(refused.job().note, "Couldn't open app");
  assert.deepEqual(refused.desktop, []);
});

test("the names a screen reader and the menu use", async () => {
  const { widget } = await opened();

  assert.equal(widget.appName(1), "Konsole");
  assert.equal(widget.folderDescription("/home/user one/work"), "Open folder, ~/work");
});
