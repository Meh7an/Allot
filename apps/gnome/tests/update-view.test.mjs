import assert from "node:assert/strict";
import { test } from "node:test";

import {
  HIDDEN_UPDATE,
  NO_PRESS,
  UPDATING_TEXT,
  isNewer,
  isUpdating,
  updateView,
} from "../allot@mehran.tech/lib/update-view.js";
import { NOW_MS } from "./handoff.mjs";

/** @import { UpdateStatus } from "../allot@mehran.tech/contract.g.mjs" */

const CLOCK = {
  nowMs: NOW_MS,
  timeOfDay: (/** @type {number} */ ms) => `at ${ms - NOW_MS}`,
};

/**
 * @param {Partial<UpdateStatus>} [fields]
 * @returns {UpdateStatus}
 */
function status(fields = {}) {
  return {
    announce: null,
    checked_at_ms: NOW_MS - 60_000,
    installed: "0.6.1",
    latest: "0.7.0",
    notes: [],
    reason: null,
    release_url: "https://github.com/example/allot/releases/tag/v0.7.0",
    state: "available",
    ...fields,
  };
}

/**
 * @param {Partial<UpdateStatus>} [fields]
 * @param {import("../allot@mehran.tech/lib/update-view.js").UpdatePress} [press]
 * @param {string | null} [ownVersion]
 */
function view(fields = {}, press = NO_PRESS, ownVersion = null) {
  return updateView("running", status(fields), press, ownVersion, CLOCK);
}

test("nothing shows without a running allotd, or from one that does not check", () => {
  assert.equal(updateView("stopped", status(), NO_PRESS, null, CLOCK), HIDDEN_UPDATE);
  assert.equal(updateView("starting", status(), NO_PRESS, null, CLOCK), HIDDEN_UPDATE);
  assert.equal(updateView("running", null, NO_PRESS, null, CLOCK), HIDDEN_UPDATE);
  assert.equal(updateView("running", undefined, NO_PRESS, null, CLOCK), HIDDEN_UPDATE);
});

test("a release that is out is offered with Update and Check Now", () => {
  const shown = view();

  assert.equal(shown.title, "Allot 0.7.0 is available");
  assert.equal(shown.banner, true);
  assert.equal(shown.failed, false);
  assert.deepEqual(
    [shown.updateText, shown.canUpdate, shown.checkText, shown.canCheck],
    ["Update", true, "Check Now", true],
  );
  assert.equal(shown.checked, "Last checked at -60000");
});

test("a check in progress keeps a newer release on offer, and says it is checking", () => {
  const offered = view({ state: "checking" });
  assert.equal(offered.title, "Allot 0.7.0 is available");
  assert.deepEqual(
    [offered.checkText, offered.canCheck, offered.canUpdate],
    ["Checking…", false, false],
  );

  const plain = view({ state: "checking", latest: "0.6.1" });
  assert.equal(plain.title, "Checking for updates…");
  assert.equal(plain.banner, false);
  assert.equal(plain.checkText, "Checking…");
});

test("an update under way says so and offers nothing", () => {
  const shown = view({ state: "installing" });

  assert.equal(shown.title, "Updating to 0.7.0…");
  assert.equal(shown.banner, true);
  assert.equal(shown.updateText, UPDATING_TEXT);
  assert.equal(shown.canUpdate, false);
  assert.equal(shown.checkText, "");
  assert.equal(isUpdating({ update: status({ state: "installing" }) }), true);
  assert.equal(isUpdating({ update: status() }), false);
  assert.equal(isUpdating(null), false);
});

test("an update that did not finish says why, and offers Try Again", () => {
  const shown = view({ state: "install_failed", reason: "the download was cut off" });

  assert.equal(shown.title, "The update to 0.7.0 did not finish");
  assert.equal(shown.detail, "The download was cut off.");
  assert.equal(shown.updateText, "Try Again");
  assert.equal(shown.canUpdate, true);
  assert.equal(shown.failed, true);
  assert.equal(shown.banner, true);
});

test("a failed check shows why in the card but not as a banner", () => {
  const shown = view({ state: "check_failed", reason: "no network" });

  assert.equal(shown.title, "Could not check for updates");
  assert.equal(shown.detail, "No network.");
  assert.equal(shown.banner, false);
  assert.equal(shown.canCheck, true);
});

test("the quiet states have a title and Check Now, and no banner", () => {
  const upToDate = view({ state: "up_to_date" });
  assert.equal(upToDate.title, "Allot 0.6.1 is up to date");
  assert.equal(upToDate.banner, false);
  assert.equal(upToDate.canCheck, true);

  const unchecked = view({ state: "unchecked", checked_at_ms: null });
  assert.equal(unchecked.title, "Not checked for updates yet");
  assert.equal(unchecked.checked, "");

  const off = view({ state: "disabled" });
  assert.equal(off.title, "Update checks are off");
  assert.equal(off.checkText, "");
  assert.equal(off.updateText, "");
});

test("a press shows while allotd has not moved on, and a refusal says why", () => {
  const checking = view({ state: "up_to_date" }, { pending: "checking", problem: null });
  assert.equal(checking.checkText, "Checking…");
  assert.equal(checking.canCheck, false);

  const starting = view({}, { pending: "starting", problem: null });
  assert.equal(starting.updateText, UPDATING_TEXT);
  assert.equal(starting.canUpdate, false);
  assert.equal(starting.canCheck, false);

  const refused = view({}, { pending: "none", problem: "an update is already running" });
  assert.equal(refused.detail, "An update is already running.");
  assert.equal(refused.canUpdate, true);
});

test("notes show until the panel is the installed version, and never without a version", () => {
  const notes = ["Allot's panel loads its new version at your next login."];

  assert.deepEqual(view({ state: "up_to_date", notes }, NO_PRESS, null).notes, []);
  assert.deepEqual(view({ state: "up_to_date", notes }, NO_PRESS, "0.6.0").notes, notes);
  assert.deepEqual(view({ state: "up_to_date", notes }, NO_PRESS, "0.6.1").notes, []);
});

test("the last check names its day when it was not today", () => {
  const today = view({ checked_at_ms: NOW_MS - 60_000 });
  assert.match(today.checked, /^Last checked at /);

  const earlier = view({ checked_at_ms: NOW_MS - 3 * 86_400_000 });
  assert.ok(earlier.checked.startsWith("Last checked "));
  assert.ok(earlier.checked.endsWith(" at -259200000"));
  assert.notEqual(earlier.checked, "Last checked at -259200000");
});

test("betas are ordered before their release and among themselves", () => {
  assert.equal(isNewer("0.7.0-beta.1", "0.6.1"), true);
  assert.equal(isNewer("0.7.0-beta.2", "0.7.0-beta.1"), true);
  assert.equal(isNewer("0.7.0-beta.10", "0.7.0-beta.9"), true);
  assert.equal(isNewer("0.7.0-rc.1", "0.7.0-beta.2"), true);
  assert.equal(isNewer("0.7.0-beta.1", "0.7.0-beta"), true);
  assert.equal(isNewer("0.7.0-beta", "0.7.0-1"), true);
  assert.equal(isNewer("0.7.0", "0.7.0-beta.2"), true);
  assert.equal(isNewer("0.7.0-beta.1", "0.7.0-beta.1"), false);
  assert.equal(isNewer("0.6.1", "0.7.0-beta.1"), false);
});

test("a release is newer by its numbers", () => {
  assert.equal(isNewer("0.7.0", "0.6.1"), true);
  assert.equal(isNewer("0.10.0", "0.9.0"), true);
  assert.equal(isNewer("0.6.1", "0.6.1"), false);
  assert.equal(isNewer("0.6.0", "0.6.1"), false);
  assert.equal(isNewer("0.7.0-rc.1", "0.7.0"), false);
  assert.equal(isNewer("1.0", "0.9.9"), true);
  assert.equal(isNewer(null, "0.6.1"), false);
  assert.equal(isNewer("nightly", "0.6.1"), false);
});
