// The two links of a job card in the popup's model: which are live, what a press does, and the
// failure note.

import assert from "node:assert/strict";
import { test } from "node:test";

import {
  bringNote,
  folderNote,
  menuShowText,
  openFolderDescription,
  showText,
} from "../allot@mehran.tech/lib/job-links.js";
import { PopupModel } from "../allot@mehran.tech/lib/popup-model.js";
import { active, buildState, queued, session } from "./support.mjs";

/** @import { BringOutcome, FolderOutcome } from "../allot@mehran.tech/lib/job-links.js" */

const ALICE = "a1b2c3d4-0000-4000-8000-000000000001";
const BOB = "b1b2c3d4-0000-4000-8000-000000000002";
const FOLDER = "/home/user/work/app";
const CHAIN = [
  { pid: 100, start_time: 1, name: "claude", exe: "/usr/bin/claude" },
  { pid: 50, start_time: 1, name: "ptyxis", exe: "/usr/bin/ptyxis" },
];

class FakeLinker {
  /** @type {BringOutcome} */
  outcome = "shown";
  /** @type {FolderOutcome} */
  folder = "opened";
  /** @type {string | null} */
  name = "Terminal";
  /** @type {unknown[][]} */
  calls = [];

  appName = () => this.name;

  onRaise = () => {};

  bring = (chain, folder, onFound) => {
    this.calls.push(["bring", chain, folder]);
    if (this.outcome === "shown") {
      onFound();
      this.onRaise();
    }
    return this.outcome;
  };

  openFolder = async (path) => {
    this.calls.push(["openFolder", path]);
    return this.folder;
  };
}

/** @param {object} [options] */
function state(options = {}) {
  const chain = options.chain ?? CHAIN;
  const openable = options.openable ?? true;
  return buildState({
    sessions: [
      { ...session(ALICE), cwd_openable: openable },
      { ...session(BOB, { cwd: null }), cwd_openable: true },
    ],
    active: [
      { ...active(1, ALICE), host_chain: chain },
      { ...active(2, BOB), host_chain: chain },
    ],
    queue: [queued(3, ALICE)],
  });
}

function setUp(options = {}) {
  let nowMs = 1000;
  const model = new PopupModel(() => nowMs);
  const linker = new FakeLinker();
  const seen = { closed: 0, spoken: [], changes: [] };
  model.linker = linker;
  model.onLinkDone = () => seen.closed++;
  model.onAnnounce = (text) => seen.spoken.push(text);
  model.onChange = (change) => seen.changes.push(change);
  const shown = state(options);
  const poll = (status = "running") =>
    model.apply(
      { status, state: status === "running" ? shown : null, version: null, detail: null },
      shown,
    );
  poll();
  return {
    model,
    linker,
    seen,
    poll,
    tick: (ms) => {
      nowMs += ms;
      model.refresh();
    },
    row: (id) => model.snapshot.groups.flatMap((group) => group.jobs).find((job) => job.id === id),
  };
}

test("an active job links both texts, a queued one only its folder", () => {
  const { row } = setUp();

  assert.deepEqual(row(1).links, { command: true, folder: true });
  assert.deepEqual(row(3).links, { command: false, folder: true });
});

test("a folder that comes only from the lease is not a link", () => {
  const { row } = setUp();

  assert.equal(row(2).session.projectPath, FOLDER);
  assert.deepEqual(row(2).links, { command: true, folder: false });
});

test("no chain and no openable folder leave plain text", () => {
  const { row, model, linker } = setUp({ chain: [], openable: false });

  assert.deepEqual(row(1).links, { command: false, folder: false });
  model.pressShow(1);
  assert.equal(model.pressOpenFolder(1), null);
  assert.deepEqual(linker.calls, []);
});

test("last known and stopped jobs have no command link", () => {
  const { row, poll } = setUp();

  poll("stopped");

  assert.deepEqual(row(1).links, { command: false, folder: true });
});

test("bringing the app forward closes the popup before the window comes up", () => {
  const { model, linker, seen, row } = setUp();
  let closedAtRaise = 0;
  linker.onRaise = () => {
    closedAtRaise = seen.closed;
  };

  model.pressShow(1);

  assert.equal(closedAtRaise, 1);
  assert.deepEqual(linker.calls, [["bring", row(1).hostChain, FOLDER]]);
  assert.equal(seen.closed, 1);
  assert.deepEqual(seen.spoken, []);
  assert.equal(row(1).note, "");
});

test("Stay open and Pin keep the popup after a link worked", async () => {
  const { model, seen } = setUp();

  model.toggleStayOpen();
  model.pressShow(1);
  model.togglePinned();
  await model.pressOpenFolder(1);

  assert.equal(seen.closed, 0);
});

test("a failure keeps the popup open and shows its note for 4 seconds", () => {
  const { model, linker, seen, row, tick } = setUp();
  linker.outcome = "no-window";

  model.pressShow(1);

  assert.equal(row(1).note, "Terminal has no window to show");
  assert.equal(row(2).note, "");
  assert.equal(row(1).links.command, true);
  assert.equal(seen.closed, 0);
  assert.deepEqual(seen.spoken, ["Terminal has no window to show"]);
  assert.equal(model.nextStopChangeMs, 4000);
  tick(3999);
  assert.equal(row(1).note, "Terminal has no window to show");
  tick(1);
  assert.equal(row(1).note, "");
  assert.equal(model.nextStopChangeMs, null);
});

test("a second failure restarts the note, and a success ends it", () => {
  const { model, linker, row, tick } = setUp();
  linker.outcome = "no-window";
  model.pressShow(1);
  tick(3000);

  model.pressShow(1);
  tick(3000);

  assert.notEqual(row(1).note, "");
  linker.outcome = "shown";
  model.pressShow(1);
  assert.equal(row(1).note, "");
});

test("a gone app turns the command plain until the next poll and keeps its name", () => {
  const { model, linker, row, poll } = setUp();
  assert.equal(model.appName(1), "Terminal");
  linker.name = null;
  linker.outcome = "gone";

  model.pressShow(1);

  assert.equal(row(1).note, "Terminal is no longer running");
  assert.equal(row(1).links.command, false);
  model.pressShow(1);
  assert.equal(linker.calls.length, 1);
  poll();
  assert.equal(row(1).links.command, true);
  assert.equal(row(1).note, "Terminal is no longer running");
});

test("a folder opens, or says why it did not", async () => {
  const { model, linker, seen, row } = setUp();

  await model.pressOpenFolder(1);
  assert.deepEqual(linker.calls, [["openFolder", FOLDER]]);
  assert.equal(seen.closed, 1);

  linker.folder = "missing";
  await model.pressOpenFolder(3);
  assert.equal(row(3).note, "The folder app no longer exists");
  assert.equal(seen.closed, 1);
  assert.equal(seen.changes.at(-1).snapshot, true);
});

test("the words follow the app's name", () => {
  assert.equal(showText("Terminal"), "Show Terminal");
  assert.equal(showText(null), "Show app");
  assert.equal(menuShowText(null), "Show App");
  assert.equal(bringNote("gone", null), "The app is no longer running");
  assert.equal(folderNote("failed", "app"), "Couldn't open app");
});

test("the folder's description shortens the home folder only as a whole segment", () => {
  const cases = [
    ["/home/user/work", "/home/user", "Open folder, ~/work"],
    ["/home/user", "/home/user/", "Open folder, ~"],
    ["/home/username/work", "/home/user", "Open folder, /home/username/work"],
    ["/srv/app", "", "Open folder, /srv/app"],
  ];
  for (const [path, home, expected] of cases) {
    assert.equal(openFolderDescription(path, home), expected);
  }
});
