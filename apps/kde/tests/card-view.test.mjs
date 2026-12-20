import assert from "node:assert/strict";
import { test } from "node:test";

import {
  AUTO_CHIP,
  AUTO_NAME,
  AUTO_TOOLTIP,
  benchmarkColor,
  benchmarkInk,
  cardDescription,
  contrastRatio,
  detailMarkup,
  detailWraps,
  edgeColor,
  isDark,
  isHighContrast,
  meterColumns,
  rowById,
  rowIds,
  scaledMs,
  sparkPoints,
  splitIds,
  stepState,
  trackColor,
  withAlpha,
} from "../src/card-view.js";

const WHITE = { r: 1, g: 1, b: 1 };
const BLACK = { r: 0, g: 0, b: 0 };
// Breeze Dark's and Breeze Light's text on their view backgrounds.
const BREEZE_DARK = {
  text: { r: 0.988, g: 0.988, b: 0.988 },
  back: { r: 0.078, g: 0.086, b: 0.094 },
};
const BREEZE_LIGHT = {
  text: { r: 0.137, g: 0.149, b: 0.161 },
  back: { r: 1, g: 1, b: 1 },
};

/**
 * @param {Record<string, unknown>} fields
 * @returns {any}
 */
function card(fields) {
  return { strong: "", detail: "", icon: "none", ...fields };
}

test("row ids survive as one string, so only a change of rows rebuilds the views", () => {
  const rows = [{ id: "cpu" }, { id: "gpu:0" }];

  assert.equal(rowIds(rows), "cpu\ngpu:0");
  assert.deepEqual(splitIds(rowIds(rows)), ["cpu", "gpu:0"]);
  assert.deepEqual(splitIds(rowIds([])), []);
});

test("a view finds its row, or an empty one for the moment after it leaves", () => {
  const row = /** @type {any} */ ({ id: "cpu", label: "CPU" });

  assert.equal(rowById([row], "cpu"), row);
  const gone = rowById([row], "gpu:0");
  assert.equal(gone.label, "");
  assert.equal(gone.reserved, null);
  assert.deepEqual(gone.spark, []);
});

test("the sparkline runs across the width, oldest first, with 0 at the bottom", () => {
  assert.deepEqual(sparkPoints([0, 0.5, 1], 36, 14), [
    { x: 0, y: 14 },
    { x: 18, y: 7 },
    { x: 36, y: 0 },
  ]);
  assert.deepEqual(sparkPoints([0.5], 36, 14), [{ x: 0, y: 7 }]);
  assert.deepEqual(sparkPoints([], 36, 14), []);
});

test("a duration follows Plasma's animation speed and ends at Instant", () => {
  assert.equal(scaledMs(240, 200), 240);
  assert.equal(scaledMs(240, 100), 120);
  assert.equal(scaledMs(240, 400), 480);
  assert.equal(scaledMs(240, 0), 0);
});

test("a colour with an opacity reads as #aarrggbb", () => {
  assert.equal(withAlpha({ r: 1, g: 0, b: 0.5 }, 0.5), "#80ff0080");
  assert.equal(withAlpha({ r: 0, g: 0, b: 0 }, 0.04), "#0a000000");
});

test("meter columns keep the handoff's widths until the text outgrows them", () => {
  const base = { minLabel: 48, minValue: 108, minBar: 48, room: 310 };

  assert.deepEqual(meterColumns({ ...base, labelText: 40, valueText: 90 }), {
    label: 48,
    value: 108,
  });
  assert.deepEqual(meterColumns({ ...base, labelText: 70, valueText: 130 }), {
    label: 70,
    value: 130,
  });
});

test("the value column gives way before the bar", () => {
  const base = { minLabel: 48, minValue: 108, minBar: 48, room: 310 };

  assert.deepEqual(meterColumns({ ...base, labelText: 100, valueText: 200 }), {
    label: 100,
    value: 162,
  });
  assert.deepEqual(meterColumns({ ...base, labelText: 300, valueText: 200 }), {
    label: 300,
    value: 0,
  });
});

test("contrast runs from 1 for equal colours to 21 for black on white", () => {
  assert.equal(contrastRatio(WHITE, WHITE), 1);
  assert.equal(Math.round(contrastRatio(WHITE, BLACK)), 21);
});

test("only a near-pure black and white scheme counts as high contrast", () => {
  assert.equal(isHighContrast(WHITE, BLACK), true);
  assert.equal(isHighContrast(BLACK, WHITE), true);
  assert.equal(isHighContrast(BREEZE_DARK.text, BREEZE_DARK.back), false);
  assert.equal(isHighContrast(BREEZE_LIGHT.text, BREEZE_LIGHT.back), false);
});

test("edges go solid and tracks stronger only in high contrast", () => {
  assert.equal(edgeColor(WHITE, BLACK, 0.14), "#ffffffff");
  assert.equal(trackColor(WHITE, BLACK, 0.08), "#59ffffff");
  assert.equal(
    edgeColor(BREEZE_LIGHT.text, BREEZE_LIGHT.back, 0.14),
    withAlpha(BREEZE_LIGHT.text, 0.14),
  );
  assert.equal(
    trackColor(BREEZE_DARK.text, BREEZE_DARK.back, 0.08),
    withAlpha(BREEZE_DARK.text, 0.08),
  );
});

test("the Benchmark purple and its ink follow the background's lightness", () => {
  const dark = isDark({ r: 0.1, g: 0.1, b: 0.12 });
  const light = isDark({ r: 0.95, g: 0.95, b: 0.95 });

  assert.equal(dark, true);
  assert.equal(light, false);
  assert.equal(benchmarkColor(dark), "#c9a8f0");
  assert.equal(benchmarkInk(dark), "#1a1a1a");
  assert.equal(benchmarkColor(light), "#6f3fb0");
  assert.equal(benchmarkInk(light), "#ffffff");
});

test("the detail line bolds its start and escapes what comes from outside", () => {
  assert.equal(detailMarkup(card({ detail: "cargo 1 · 8 cores" })), "cargo 1 · 8 cores");
  assert.equal(
    detailMarkup(card({ strong: "Stopped", detail: " · Claude was notified" })),
    "<b>Stopped</b> · Claude was notified",
  );
  assert.equal(detailMarkup(card({ detail: "a<b> & <c" })), "a&lt;b&gt; &amp; &lt;c");
});

test("only a line with an icon wraps", () => {
  assert.equal(detailWraps(card({})), false);
  assert.equal(detailWraps(card({ icon: "timer" })), true);
  assert.equal(detailWraps(card({ icon: "check" })), true);
});

test("each step is past, current or upcoming", () => {
  assert.equal(stepState("drain", "quiet"), "past");
  assert.equal(stepState("quiet", "quiet"), "current");
  assert.equal(stepState("run", "quiet"), "upcoming");
  assert.equal(stepState("run", "done"), "past");
});

test("the Auto chip shares the panel's one wording and a screen reader reads it after the class chip", () => {
  assert.equal(AUTO_CHIP, "Auto");
  assert.equal(AUTO_NAME, "Automatic lease");
  assert.equal(
    AUTO_TOOLTIP,
    "Automatic lease: Allot took it for this one Claude command and ends it with the command",
  );
  const job = (/** @type {boolean} */ isAutomatic) =>
    /** @type {any} */ ({
      command: "cargo build",
      session: { shortId: "a1b2c3d4", project: "allot", usage: "1.5 cores" },
      card: {
        chip: "CPU heavy",
        isAutomatic,
        strong: "",
        detail: "cargo 42 · 4 cores",
        detailTooltip: "",
        time: "1:05",
      },
    });

  assert.equal(
    cardDescription(job(true)),
    "a1b2c3d4, allot, 1.5 cores, cargo build, CPU heavy, Automatic lease, cargo 42 · 4 cores, 1:05",
  );
  assert.equal(
    cardDescription(job(false)),
    "a1b2c3d4, allot, 1.5 cores, cargo build, CPU heavy, cargo 42 · 4 cores, 1:05",
  );
});
