import assert from "node:assert/strict";
import { test } from "node:test";

import { MISSES_UNTIL_STOPPED } from "../../gnome/allot@mehran.tech/lib/poller.js";
import { UPDATE_HOLD_MS } from "../../gnome/allot@mehran.tech/lib/update-view.js";
import { FakeTimers, fixtureText, settle } from "../../gnome/tests/support.mjs";
import { fakeHost } from "./support.mjs";

const HOME = "/home/user one/.allot";
const SETTINGS_FILE = `${HOME}/tray.json`;
const BASE = "http://127.0.0.1:47823/";

/**
 * @param {object} [fields]
 * @returns {object}
 */
function updateStatus(fields = {}) {
  return {
    announce: null,
    checked_at_ms: null,
    installed: "0.6.1",
    latest: "0.7.0",
    notes: [],
    reason: null,
    release_url: null,
    state: "available",
    ...fields,
  };
}

/**
 * A started widget against a daemon whose update status the test sets.
 *
 * @param {object} [options]
 * @param {object} [options.update] The daemon's update status.
 * @param {string} [options.ownVersion]
 * @param {object} [options.panel] What `tray.json` says.
 * @param {Record<string, string>} [options.files] Other files, by absolute path.
 */
async function started(options = {}) {
  const timers = new FakeTimers();
  const daemon = { up: true, update: options.update ?? updateStatus() };
  /** @type {{ url: string, body: string | undefined }[]} */
  const posts = [];
  const clock = { ms: 1_000 };
  const idle = JSON.parse(fixtureText("ui-state-idle.json"));
  const subject = fakeHost({
    timers,
    now: () => clock.ms,
    ...(options.ownVersion === undefined ? {} : { ownVersion: options.ownVersion }),
    files: {
      [`${HOME}/token`]: "t",
      [SETTINGS_FILE]: JSON.stringify({ first_run_shown: true, ...options.panel }),
      ...options.files,
    },
    daemon: (request) => {
      if (!daemon.up) {
        return null;
      }
      if (request.method === "POST") {
        posts.push({ url: request.url, body: request.body });
        return { status: request.url.endsWith("/announced") ? 200 : 202, body: "{}" };
      }
      return { status: 200, body: JSON.stringify({ ...idle, update: daemon.update }) };
    },
  });
  subject.widget.start();
  await settle();
  return Object.assign(subject, {
    daemon,
    posts,
    clock,
    poll: async () => {
      timers.fireAll();
      await settle();
    },
  });
}

test("a release that is out shows the banner, and a notice that allotd hears of", async () => {
  const subject = await started({ update: updateStatus({ announce: "0.7.0" }) });

  assert.equal(subject.widget.model.update.title, "Allot 0.7.0 is available");
  assert.equal(subject.widget.model.update.banner, true);
  const [sent] = subject.notifications;
  assert.equal(sent?.fields.title, "Allot 0.7.0 is available");
  assert.deepEqual(
    sent?.fields.buttons.map((button) => button.label),
    ["Update"],
  );
  assert.deepEqual(subject.posts, [
    { url: `${BASE}update/announced`, body: '{"version":"0.7.0"}' },
  ]);
  subject.widget.stop();
});

test("the notice's Update asks allotd and opens the popup", async () => {
  const subject = await started({ update: updateStatus({ announce: "0.7.0" }) });

  subject.notifications[0]?.press("Update");
  await settle();

  assert.ok(subject.posts.some((post) => post.url === `${BASE}update/start`));
  assert.equal(subject.expands, 1);
  assert.equal(subject.widget.model.update.updateText, "Updating…");
  subject.widget.stop();
});

test("the toggle and System Settings turning notifications off leave a release alone", async () => {
  const off = await started({
    update: updateStatus({ announce: "0.7.0" }),
    panel: { notifications: { update_available: false } },
  });
  assert.deepEqual(off.notifications, []);
  assert.deepEqual(off.posts, []);
  assert.equal(off.widget.model.update.banner, true, "the banner shows whatever the toggle says");
  off.widget.stop();

  const silenced = await started({
    update: updateStatus({ announce: "0.7.0" }),
    files: { "/home/user one/.config/plasmanotifyrc": "[Services][allot]\nShowPopups=false\n" },
  });
  silenced.posts.length = 0;
  silenced.daemon.update = updateStatus({ announce: "0.8.0", latest: "0.8.0" });
  await silenced.poll();
  assert.equal(silenced.widget.notificationsOff, true);
  assert.equal(silenced.notifications.some((sent) => sent.fields.title.includes("0.8.0")), false);
  assert.deepEqual(silenced.posts, []);
  silenced.widget.stop();
});

test("Update and Check Now ask allotd, and Updating… shows until allotd moves on", async () => {
  const subject = await started();

  subject.widget.pressCheckUpdate();
  await settle();
  subject.widget.pressUpdate();
  await settle();

  assert.deepEqual(
    subject.posts.map((post) => post.url),
    [`${BASE}update/check`, `${BASE}update/start`],
  );
  assert.equal(subject.widget.model.update.updateText, "Updating…");

  subject.daemon.update = updateStatus({ state: "installing" });
  await subject.poll();
  assert.equal(subject.widget.model.update.title, "Updating to 0.7.0…");
  subject.widget.stop();
});

test("the panel's own version decides whether the notes show", async () => {
  const notes = ["Allot's KDE widget loads its new version at your next login."];
  const update = updateStatus({ state: "up_to_date", notes });

  const older = await started({ update, ownVersion: "0.6.0" });
  assert.deepEqual(older.widget.model.update.notes, notes);
  older.widget.stop();

  const current = await started({ update, ownVersion: "0.6.1" });
  assert.deepEqual(current.widget.model.update.notes, []);
  current.widget.stop();

  const tree = await started({ update, ownVersion: "" });
  assert.deepEqual(tree.widget.model.update.notes, []);
  tree.widget.stop();

  const unknown = await started({ update });
  assert.deepEqual(unknown.widget.model.update.notes, []);
  unknown.widget.stop();
});

test("allotd restarting for an update is not a stopped service for two minutes", async () => {
  const subject = await started({ update: updateStatus({ state: "installing" }) });
  subject.daemon.up = false;

  for (let miss = 0; miss < MISSES_UNTIL_STOPPED + 2; miss += 1) {
    await subject.poll();
  }
  assert.equal(subject.widget.model.status, "running");
  assert.equal(subject.widget.model.update.title, "Updating to 0.7.0…");
  assert.deepEqual(subject.notifications, []);

  subject.daemon.up = true;
  subject.daemon.update = updateStatus({ state: "up_to_date", installed: "0.7.0" });
  await subject.poll();
  assert.equal(subject.widget.model.status, "running");
  assert.equal(subject.widget.model.update.title, "Allot 0.7.0 is up to date");
  subject.widget.stop();
});

test("an update that never brings allotd back ends as a stop, without a notification", async () => {
  const subject = await started({ update: updateStatus({ state: "installing" }) });
  subject.daemon.up = false;
  await subject.poll();

  subject.clock.ms += UPDATE_HOLD_MS;
  await subject.poll();

  assert.equal(subject.widget.model.status, "stopped");
  assert.deepEqual(subject.notifications, []);
  subject.widget.stop();
});

test("the Settings window's card shares the popup's actions", async () => {
  const subject = await started();
  const model = await subject.widget.settingsWindow(
    { confirm: () => {}, notify: () => {}, openPath: () => {}, now: () => subject.clock.ms },
    (value) => String(value),
  );

  await model.pollUpdate();
  assert.equal(model.updateCard.title, "Allot 0.7.0 is available");

  model.pressUpdate();
  await settle();

  assert.ok(subject.posts.some((post) => post.url === `${BASE}update/start`));
  assert.equal(subject.widget.model.update.updateText, "Updating…");
  assert.equal(model.updateCard.updateText, "Updating…");
  subject.widget.stop();
});
