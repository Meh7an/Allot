// The job-link cases every port runs: contract/text-fixtures/job-links.json. A window case
// applies to GNOME and KDE when its expect has a "linux" key: the index of the window to
// bring forward, or null. GNOME runs them on lib/job-links.js, KDE on its copy of it.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { REPO_DIR } from "./support.mjs";

/** @import { HostProcess } from "../allot@mehran.tech/contract.g.mjs" */
/** @import * as links from "../allot@mehran.tech/lib/job-links.js" */
/** @import { HostWindow, LinkRow } from "../allot@mehran.tech/lib/job-links.js" */

/**
 * @typedef {object} JobLinkCases
 * @property {{ path: string, name: string }[]} folder_names
 * @property {{ title: string, folder: string, hit: boolean }[]} titles
 * @property {{
 *   name: string,
 *   folder: string,
 *   chain: HostProcess[],
 *   windows?: HostWindow[],
 *   expect: { linux?: number | null },
 * }[]} windows
 * @property {{
 *   name: string,
 *   row: LinkRow,
 *   chain: HostProcess[],
 *   cwd_openable: boolean,
 *   app_gone: boolean,
 *   expect: { command: boolean, folder: boolean },
 * }[]} links
 */

/**
 * Registers the shared cases against one copy of the module.
 *
 * @param {typeof links} rules
 * @returns {void}
 */
export function runJobLinkCases(rules) {
  /** @type {JobLinkCases} */
  const cases = JSON.parse(
    readFileSync(new URL("contract/text-fixtures/job-links.json", REPO_DIR), "utf8"),
  );

  test("folder names are the last segment of the path", () => {
    for (const entry of cases.folder_names) {
      assert.equal(rules.folderName(entry.path), entry.name, entry.path);
    }
  });

  test("titles name the folder only as a whole segment", () => {
    for (const entry of cases.titles) {
      assert.equal(rules.titleNamesFolder(entry.title, entry.folder), entry.hit, entry.title);
    }
  });

  test("the nearest window owner, then the title, then the most recent window is picked", () => {
    const applying = cases.windows.filter((entry) => entry.expect.linux !== undefined);
    assert.ok(applying.length > 0);
    for (const entry of applying) {
      const pick = rules.pickWindow(entry.chain, entry.windows ?? [], entry.folder);
      assert.equal(pick, entry.expect.linux, entry.name);
    }
  });

  test("only an active job with a live chain has a command link", () => {
    for (const entry of cases.links) {
      assert.deepEqual(
        rules.jobLinks(entry.row, entry.chain, entry.cwd_openable, entry.app_gone),
        entry.expect,
        entry.name,
      );
    }
  });
}
