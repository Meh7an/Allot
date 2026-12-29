import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

import { INDICATOR_ICONS, iconFile } from "../../gnome/allot@mehran.tech/lib/indicator-status.js";
import { ALLOTD_PAGES } from "../../gnome/allot@mehran.tech/lib/settings-window.js";
import { FakeTimers, fixtureText, settle } from "../../gnome/tests/support.mjs";
import {
  NOTIFY_COMPONENT,
  NOTIFY_EVENT,
  NOTIFY_RC_FILE,
} from "../src/notification-state.js";
import { CODE_DIR, emit, withoutPrivateNames } from "../tools/emit.mjs";
import { FakeRowModel, PACKAGE_DIR, catAnswer, fakeRequests } from "./support.mjs";

/** @param {URL} dir @param {string} [prefix] @returns {string[]} */
function filesUnder(dir, prefix = "") {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory()
      ? filesUnder(new URL(`${entry.name}/`, dir), `${prefix}${entry.name}/`)
      : [`${prefix}${entry.name}`],
  );
}

test("the generated code is current: run pnpm build after changing its sources", () => {
  const expected = emit();

  assert.deepEqual(filesUnder(CODE_DIR).sort(), [...expected.keys()].sort());
  for (const [path, contents] of expected) {
    assert.equal(readFileSync(new URL(path, CODE_DIR), "utf8"), contents, path);
  }
});

test("every generated file and import is a .mjs, as Qt 6.10 reads a .js as a plain script", () => {
  for (const [path, contents] of emit()) {
    assert.match(path, /\.mjs$/);
    assert.doesNotMatch(contents, /^(import|export|\}) .*\.js"/m, path);
  }
});

test("no view names an accessibility property that Qt 6.10 lacks", () => {
  const ui = new URL("contents/ui/", PACKAGE_DIR);
  for (const view of readdirSync(ui)) {
    const text = readFileSync(new URL(view, ui), "utf8");
    assert.doesNotMatch(text, /^\s*Accessible\.(expandable|expanded):/m, view);
  }
});

test("no generated code uses a WeakMap, which Qt 6.12's collector corrupts", () => {
  for (const [path, contents] of emit()) {
    assert.doesNotMatch(contents, /WeakMap|__classPrivateField/, path);
  }
});

test("private members become plain ones, and colours and comments stay", () => {
  const code = [
    "class A {",
    "  #count = 0;",
    "  static #shared = 1;",
    "  get #size() { return 1; }",
    "  async #load() { await this.#read(other?.#count); }",
    '  colour = "#aabbcc"; // `#N` stays',
    "}",
  ].join("\n");

  assert.equal(
    withoutPrivateNames(code),
    [
      "class A {",
      "  _count = 0;",
      "  static _shared = 1;",
      "  get _size() { return 1; }",
      "  async _load() { await this._read(other?._count); }",
      '  colour = "#aabbcc"; // `#N` stays',
      "}",
    ].join("\n"),
  );
});

test("metadata names the plugin id and the Plasma 6.0 API", () => {
  const metadata = JSON.parse(readFileSync(new URL("metadata.json", PACKAGE_DIR), "utf8"));

  assert.equal(metadata.KPlugin.Id, "tech.mehran.allot");
  assert.equal(metadata.KPackageStructure, "Plasma/Applet");
  assert.equal(metadata["X-Plasma-API-Minimum-Version"], "6.0");
});

test("metadata has the fields Add Widgets and the KDE Store show, and no version", () => {
  const { KPlugin } = JSON.parse(readFileSync(new URL("metadata.json", PACKAGE_DIR), "utf8"));

  assert.equal(KPlugin.Category, "System Information");
  assert.equal(KPlugin.License, "MIT OR Apache-2.0");
  assert.equal(KPlugin.Website, "https://github.com/meh7an/allot");
  assert.equal(KPlugin.BugReportUrl, "https://github.com/meh7an/allot/issues");
  // Packaging stamps the release's version; kpackage compares it to decide an upgrade.
  assert.equal(KPlugin.Version, undefined);
});

test("every panel state, the header mark and the resize arrows have a recolourable icon", () => {
  const icons = new URL("contents/icons/", PACKAGE_DIR);
  const files = [
    ...INDICATOR_ICONS.map(iconFile),
    "allot-mark-symbolic.svg",
    "allot-resize-symbolic.svg",
  ];

  assert.deepEqual(readdirSync(icons).sort(), [...files].sort());
  for (const file of files) {
    const svg = readFileSync(new URL(file, icons), "utf8");
    assert.match(svg, /<style id="current-color-scheme"/, file);
    assert.doesNotMatch(svg, /#2e3436|#4e9a06|#f57900|#cc0000/, `${file} keeps a GNOME colour`);
  }
});

test("every view exists and imports generated modules that do", () => {
  const ui = new URL("contents/ui/", PACKAGE_DIR);
  const views = readdirSync(ui);

  assert.ok(views.includes("JobRow.qml") && views.includes("main.qml"));
  for (const view of views) {
    const text = readFileSync(new URL(view, ui), "utf8");
    for (const [, module = ""] of text.matchAll(/^import "\.\.\/code\/(.+)" as /gm)) {
      assert.ok(existsSync(new URL(module, CODE_DIR)), `${view} imports ${module}`);
      // Qt reads a .js import as a plain script; export syntax in one crashes plasmashell.
      assert.ok(module.endsWith(".mjs"), `${view} must import ${module} as a .mjs module`);
    }
    assert.doesNotMatch(text, /[ \t]+$/m, `${view} has trailing whitespace`);
  }
});

test("the Settings window has a page for each of allotd's pages", () => {
  const text = readFileSync(new URL("contents/ui/SettingsWindow.qml", PACKAGE_DIR), "utf8");
  const pages = [...text.matchAll(/entry: View\.ALLOTD_PAGES\[(\d+)\]/g)].map(([, index]) =>
    Number(index)
  );

  assert.deepEqual(pages, ALLOTD_PAGES.map((_page, index) => index));
});

test("every view's brackets balance outside strings and comments", () => {
  const ui = new URL("contents/ui/", PACKAGE_DIR);
  /** @type {Record<string, string>} */
  const pairs = { ")": "(", "]": "[", "}": "{" };

  for (const view of readdirSync(ui)) {
    const code = readFileSync(new URL(view, ui), "utf8")
      // A comment starts a line or follows a space; `//` inside a regex or URL does neither.
      .replace(/(^|\s)\/\/.*$/gm, "$1")
      .replace(/"(?:[^"\\\n]|\\.)*"|`(?:[^`\\]|\\.)*`|'(?:[^'\\\n]|\\.)*'/g, '""');
    /** @type {string[]} */
    const open = [];
    for (const char of code) {
      if (char === "(" || char === "[" || char === "{") {
        open.push(char);
      } else if (char in pairs) {
        assert.equal(open.pop(), pairs[char], `${view}: unmatched ${char}`);
      }
    }
    assert.deepEqual(open, [], `${view}: unclosed brackets`);
  }
});

test("the notifyrc names the component and the event the notifications use", () => {
  const url = new URL(`contents/notifications/${NOTIFY_RC_FILE}`, PACKAGE_DIR);
  const text = readFileSync(url, "utf8");

  assert.equal(NOTIFY_RC_FILE, `${NOTIFY_COMPONENT}.notifyrc`);
  assert.match(text, /^\[Global\]\n(.*\n)*Name=Allot\n/m);
  assert.match(text, new RegExp(`^\\[Event/${NOTIFY_EVENT}\\]\\n(.*\\n)*Action=Popup\\n`, "m"));
});

test("the generated widget module runs a poll", async () => {
  const { AllotWidget } = await import(new URL("widget.mjs", CODE_DIR).href);
  const timers = new FakeTimers();
  const body = fixtureText("ui-state-idle.json");
  /** @type {string[]} */
  const summaries = [];
  /** @type {any} */
  let widget = null;
  widget = new AllotWidget({
    homeUrl: "file:///home/u",
    configUrl: "file:///home/u/.config",
    dataUrl: "file:///home/u/.local/share",
    notifyRcUrl: "file:///package/allot.notifyrc",
    connectSource: (/** @type {string} */ command) =>
      queueMicrotask(() =>
        widget.deliver(command, catAnswer(command, { "/home/u/.allot/token": "t" })),
      ),
    requests: fakeRequests(() => ({ status: 200, body })),
    timers,
    rows: new FakeRowModel(),
    showRows: () => {},
    onChange: () => summaries.push(widget.model.snapshot.header.summary),
    sendNotification: () => ({ close: () => {} }),
    expand: () => {},
    scrollTo: () => {},
    openUrl: () => {},
    announce: () => {},
    log: () => {},
  });

  widget.start();
  await settle();
  widget.stop();

  assert.equal(summaries.at(-1), "Idle");
});
