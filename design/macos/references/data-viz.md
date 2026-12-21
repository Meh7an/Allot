# Data visualization

Chart choice, axes, marks, scales, number formatting, accessibility, libraries and misleading-chart checks. Loaded by S18 (data viz) and whenever a screen contains a chart; dashboard layout and KPI logic live in [dashboards](dashboards.md); the chosen look lives in [chart style modules](catalog-chart-styles.md). Numeric helpers: `python3 scripts/chart_math.py` (nice ticks, largest-remainder rounding, lie factor, bins).

Evidence note: the honesty rules (perception ranking, truncation, log scales, pie reading, area-scaled bubbles, dual axes, embellishment and memory) have studies behind them; the anatomy rules (gaps, gridline counts, stroke widths, corners, legend position) are conventions, so set them as [tokens](#chart-tokens) and do not treat them as dogma. [E]

## Contents
- [Chart selection by purpose](#chart-selection-by-purpose)
- [Chart-specific notes](#chart-specific-notes)
- [Axes and ticks](#axes-and-ticks)
- [Gridlines and data-ink](#gridlines-and-data-ink)
- [Labels, legends, tooltips, annotations and titles](#labels-legends-tooltips-annotations-and-titles)
- [Aspect ratio and banking](#aspect-ratio-and-banking)
- [Bars](#bars)
- [Lines and points](#lines-and-points)
- [Small multiples and sparklines](#small-multiples-and-sparklines)
- [Perception research](#perception-research)
- [Scales](#scales)
- [Binning](#binning)
- [Formulas](#formulas)
- [Number formatting in charts](#number-formatting-in-charts)
- [Accessibility](#accessibility)
- [Libraries](#libraries)
- [Design-system guidance compared](#design-system-guidance-compared)
- [Misleading charts](#misleading-charts)
- [Chart tokens](#chart-tokens)
- [Chart QA checklist](#chart-qa-checklist)

## Chart selection by purpose

- Choose the chart from the question first, then from Cleveland & McGill's ranking (see [Perception research](#perception-research)). [C]
  - Compare: bars or dots. Trend: lines. Composition: a single stacked bar, or a pie with ≤3-5 slices. [C]
  - Distribution: histograms or box/strip plots. Relationship: scatter. Flow: Sankey. Geography: normalized choropleths or tile maps. [C]
  - Exact values to look up: use a table ([tables vs charts](dashboards.md#tables-vs-charts)). [C]
- Index charts by purpose, with one strong default per purpose (FT-style). [C]
- FT Visual Vocabulary has nine purposes: deviation, correlation, ranking, distribution, change over time, magnitude, part-to-whole, spatial, flow. [P]
- SLDS uses the same framing: comparison, trending, relationship, part-to-whole, distribution/heatmap, metric/gauge, location, flow. [P]
- Taxonomies worth borrowing: Andy Kirk's chart chooser, Data Viz Project's catalogue of forms, and the pragmatic "bars and lines first" stance of Few and Knaflic. [C]
- Avoid Abela's chart chooser as the index: popular but criticised for omitting dot plots and distributions beyond histograms, and for steering toward pies and 3D-adjacent forms. [C]

### Decision table

| Question | Default chart | Good alternatives | Avoid | Ev |
|---|---|---|---|---|
| How do categories compare? | Horizontal bar, sorted | Dot plot, lollipop (non-zero ranges) | 3D bars, radial bars, unsorted long lists | C |
| How did A vs B change between two points? | Slope chart | Dumbbell, grouped bar (≤3 groups) | Two pies | C |
| How does it change over time? | Line | Column (≤~12 discrete periods), step (rates/prices that jump), sparkline (in-line) | Area for multiple overlapping series; smoothed splines | C |
| What is the composition of one total? | Single stacked bar or pie/donut ≤5 slices | Waffle (counts/percent), treemap (hierarchy, many parts) | Pie with >5 slices, pies that don't sum to 100% | C |
| How does composition change over time? | 100% stacked column (few periods) or small-multiple lines | Stacked area (only if the total matters and ≤4 layers) | Streamgraphs for precise reading | C |
| What is the distribution? | Histogram (one group); box + strip/beeswarm (several groups) | Density/ridgeline (many groups), violin (with points) | Bar-of-means without spread ("dynamite plots") | C |
| Are two measures related? | Scatter | Hexbin/2D density (overplotting), bubble (third variable, area-scaled), connected scatter (time) | Dual-axis line charts | C |
| Many-variable relationships | Correlation heatmap (diverging) | Scatterplot matrix, parallel coordinates (Carbon prefers to radar) | Radar with >6 axes | C |
| How does quantity flow? | Sankey | Alluvial (categories over time), chord (ECharts 6 new), network (Carbon: building blocks only) | Funnels that hide re-entry/non-linear paths | C |
| Where is it? | Choropleth of **rates** | Proportional symbols (counts), hex/tile cartogram (equal-weight regions) | Choropleths of raw counts (population maps), rainbow ramps | C |
| How far from target/zero? | Diverging bar | Bullet graph (KPI vs target), waterfall (sequential +/−) | Gauges/speedometers | C |
| What's the uncertainty? | Error bars / CI band | Fan chart (forecasts), gradient/quantile dot plots | Point estimates alone | C |
| Prices (OHLC) | Candlestick + volume bars | Line of close (consumer apps), OHLC bars | Smoothing; truncated volume bars | C |
| Schedule/process | Gantt / timeline | Swimlane | Stacked bars faking time | C |

## Chart-specific notes

- Pies: cap at about 5 slices (CFPB caps any chart at 5 data types) and use only for one part-to-whole total. [P]
- Grouped vs stacked bars: only the bottom stack segment shares a baseline, so stacked bars hide every series except the first and the total. [C]
  - Use grouped bars or small multiples when the segments matter. [C]
  - 100% stacked bars show shares but hide totals. [C]
- Funnels imply strict ordering and a monotonic drop, and hide side paths. [C]
  - Show step conversion % and absolute counts, and use bars for the steps. [C]
- Choropleths: [C]
  - Normalize per capita or per area. [C]
  - Use 5-7 classes with a sequential ramp (palette in [color](color.md#role-by-role-guidance)). [C]
  - Classification: quantile = equal counts per class, can split near-identical values; equal interval = intuitive, outliers flatten it; Jenks natural breaks = minimizes within-class variance, good for skewed data, harder to compare across maps. [C]
- Bullet graph (Few's spec) replaces gauges with a linear, colour-blind-safe form ([KPI use](dashboards.md#kpi-cards-and-delta-logic)). Components: [P]
  - a text label
  - one linear quantitative scale
  - a featured measure as a bar about ⅓ the container thickness
  - one or two comparative measures as a short perpendicular line
  - 2-5 qualitative ranges ("ideally three")
- Bullet graph ranges use intensities of a single hue, not distinct hues, "which might not be distinguishable by those who are colorblind." [P]
  - Few's black-intensity ramps: 40%/25%/10% for three ranges; 50%/35%/20%/10% for four. [P]
  - Reverse the range order for metrics where low is good. [P]
- Alternatives to dual axes: index both series to 100 ([formula](#formulas)), use two stacked panels with a shared x-axis, or use a connected scatter. [C]
- 3D: Microsoft's guidelines say avoid 3D "unless a measurable, objective value is bound to a third dimension." [P]
  - Swift Charts `Chart3D` (iOS, macOS, visionOS) is legitimate for true 3D data such as surfaces on visionOS, not for bar or pie dressing. [P]

## Axes and ticks

- Zero baselines are mandatory only where length or area encodes value. [P]
  - Carbon, the UK Government Analysis Function, Urban Institute, SLDS and Apple (WWDC22) all require zero for bars. [P]
  - Carbon and the Analysis Function explicitly allow line charts to crop the y-axis. [P]
- Correll et al. found truncation changes perceived severity for all chart types, so choose the y-range to match the size of effect that matters, and say so. [E]
- Ticks: D3 `scale.ticks()` defaults to a count hint of about 10 and returns 1/2/5 multiples (web). [P]
- Carbon: "always include an additional increment greater than the dataset," and "never change axis ticks increments to accommodate data availability." [P]
- Tick count by width: about 1 tick per 80-100px on x and per 40-50px on y. Convention, not a finding. [C] Nice-number computation: `python3 scripts/chart_math.py` (Heckbert 1, 2, 5 x 10ⁿ).
- Labels: keep text horizontal and never rotate it. When labels collide, switch to horizontal bars or label every nth tick. [C]
- Centre labels on ticks for continuous axes and between ticks for categorical axes (Analysis Function). [P]
- Units placement: [P]
  - Carbon puts the unabbreviated unit in the axis title ("Cost in thousands") and abbreviates the ticks (1K, 1.5K).
  - Analysis Function puts units once ("%" at the top of the y-axis) rather than on every tick.
- ONS: time axes get tick marks, not gridlines; categorical axes get neither. Emphasise the zero line (or the 100 line for indexed data) more than other gridlines. [P]
- When the axis doesn't start at zero, leave a gap before the first data point (ONS). [P]

## Gridlines and data-ink

- Gridline counts: ONS uses 6-10 gridlines on desktop and 3-6 on mobile; the Analysis Function sets "a maximum of ten light grey gridlines." Institutional convention, not a finding ([mobile](dashboards.md#mobile-charts)). [P]
- Gridline counts, bar gaps and stroke widths come from institutional style guides (ONS, Chart.js defaults), not from experiments. [P]
- Data-ink ratio (Tufte 1983) = data-ink / total ink used in the graphic; maximise it "within reason." [C]
- Counter-evidence: Bateman, Mandryk, Gutwin et al. (CHI 2010, "Useful Junk?", 10 participants per recall condition) found "people's accuracy in describing the embellished charts was no worse than for plain charts, and that their recall after a two-to-three-week gap was significantly better." [E]
- Borkin et al. (2013/2015): recognisable objects and colour aid memorability. [E]
- Balanced position: be minimal inside the plot area. Expressive titles, annotations and a single highlight colour are fine; decorative gradients, glows and 3D are not, because they distort values ([style modules](catalog-chart-styles.md#modules)). [C]
- Gridline contrast requirements don't apply: gridlines are "useful but not necessary" (Analysis Function). [P]
- Axes that bound a chart (heatmaps, for example) need 3:1 contrast (Carbon). [P] See [accessibility](accessibility.md#charts-and-data).

## Labels, legends, tooltips, annotations and titles

- Prefer direct labels at line ends or on bars. When a legend is unavoidable, order it to match the data order (top series first) and place it top-left above the plot. Legend position is convention. [C]
- ECharts 6 moved the default legend to the bottom; override it in dashboards so the legend is read before the data. Re-check library defaults on upgrade. [P]
- Use line-segment legend markers for line charts (Microsoft Office guidelines). [P]
- Tooltips: [C]
  - Repeat the values on both axes (Carbon).
  - Use one shared tooltip with a crosshair for multi-series time charts.
  - Order tooltip rows to match the visual stack order, and format them with the same formatter as the axis.
- Tooltips on touch: tap to pin, tap outside to dismiss, and add drag-to-scrub. [C]
- WCAG 1.4.13: tooltips must be dismissible (Esc), hoverable and persistent. [P]
- Titles state the insight, for example "Churn fell 1.2 pts after onboarding redesign" (IBM: "The title should reflect the main insight"). [P]
  - Subtitle: metric, unit, period and filter.
  - Footer: source and "Updated ...".
- Annotate events, targets and forecasts with short labels, dashed reference lines and shaded periods (Datawrapper/NYT style). [C]

## Aspect ratio and banking

- Banking to 45° (Cleveland, McGill & McGill 1988): pick the aspect ratio so the median absolute segment slope is about 45°. Compute with `python3 scripts/chart_math.py`. [E]
  - With data-unit slopes sᵢ = Δyᵢ/Δxᵢ, ranges Rx and Ry, plot width W and height H: on-screen slope = sᵢ·(Rx/Ry)·(H/W).
  - Choose H/W = (Ry/Rx) / median|sᵢ| so the median on-screen |slope| = 1.
- Refinements: Heer & Agrawala (2006) multi-scale banking finds aspect ratios for trends at several frequencies; Talbot, Gerth & Hanrahan (2011) arc-length-based banking is more stable. [E]
- In practice 2:1 to 3:1 (wide) suits most dense time series, and 16:9 suits dashboard tiles. [C]
- Minimum sizes: about 280×160px for a readable line chart with axes, and 320px wide on mobile with 3-6 gridlines ([mobile](dashboards.md#mobile-charts)). [C]

## Bars

Library defaults (web): [P]

| Source | Default | Ev |
|---|---|---|
| Chart.js | `categoryPercentage 0.8`, `barPercentage 0.9`, so a single-series bar fills 72% of its slot (gap ≈ 39% of bar width) | P |
| ECharts | `barCategoryGap '20%'`, `barGap '30%'` (series within a group) | P |
| Recharts | `barCategoryGap '10%'`, `barGap 4` (px) | P |
| Recommendation | Gap = 30-60% of bar width; within a group 0-2px gap; never let bars touch unless it's a histogram (contiguous bins, 0-1px gap) | C |

- Gap ratios are convention; defaults change on upgrade, so re-check. [C]
- Sort bars by value unless the categories are ordinal (SLDS: "Do show ordinal data in ascending or descending order"). [P]
- Rounded corners are taste. If used, round only the data end (≤4px or ≤ ¼ of the bar width) and keep the baseline end square so length is still read from a flat zero. [T]
- Never round stacked-segment interiors. [C]

## Lines and points

- Line stroke: 2px primary series (1.5px when dense, 2.5-3px highlighted), 1-1.5px at reduced opacity for context lines. Convention. [C]
- Chart.js defaults to a 3px line with 3px points (v4); override both. [P]
- Show point markers only for sparse data (≤~20 points), for the highlighted or last point, or on hover. [C]
- Point marker radius 3-4px (6-8px diameter); give ≥44pt touch targets through an invisible hit area, not bigger dots. [C]
- Interpolation: [C]
  - Use linear lines.
  - Use `d3.curveMonotoneX` only when smoothing can't create false peaks; it preserves monotonicity, while cardinal and basis curves overshoot.
  - Use `curveStepAfter` for values that change at discrete moments.
- Missing data: break the line rather than interpolating. [C]
- Carbon draws a 0.5px line and hides circles when data exists inside an axis break, and otherwise leaves the area empty. [P]
- Draw forecasts and projections dashed. Mark the partial current period (dashed last segment or hatched bar plus "Month to date"). [C]
- Scatter: 3-5px radius with fill opacity 0.3-0.7 under overplotting; add jitter for discrete values (ECharts 6 has built-in jitter); switch to hexbin or 2D density above about 5-10k points. [C]

## Small multiples and sparklines

- Small multiples (Tufte) share scales by default; the Analysis Function requires the same scale "to avoid misinterpretation." [P]
  - Use independent y-axes only when comparing shape, and label that prominently.
  - Label axes once per row or column, and order panels meaningfully.
- Sparklines (Tufte, *Beautiful Evidence*): "data-intense, design-simple, word-sized graphics." Size is convention. [C]
  - About one line of text tall (16-24px in cards), no axes.
  - Mark the last value and, optionally, min and max, plus a light band for the normal range.
  - Always label the window ("Last 30 days").
  - Sparkbars and win/loss bars work for discrete periods.

## Perception research

- Cleveland & McGill (1984) ranked elementary perceptual tasks from most to least accurate; Heer & Bostock (2010) replicated it on Mechanical Turk: [E]
  1. Position along a common scale
  2. Position along non-aligned scales
  3. Length, direction and angle
  4. Area
  5. Volume and curvature
  6. Shading and colour saturation
- Consequence: dot plots and bars beat pies, bubbles and colour for precise comparison; colour should encode categories or a secondary magnitude, not the primary comparison. [E]
- Honest charts rest on: position on a common scale for the key comparison, bars and areas from zero, bubbles scaled by area, direct labels, and a text alternative plus table on every chart ([hard floor](rules-hard-floor.md#content-honesty-floor)). [E]
- Truncation: Correll, Bertini & Franconeri (CHI 2020): "the subjective impact of axis truncation is persistent across visualizations designs, even for designs with explicit visual cues that indicate truncation has taken place." [E]
- Log scales: Romano, Sotis, Dominioni & Guidi (*Health Economics*, 2020, n = 2,000 US residents): "only 40.66%" of log-scale viewers answered a basic question (more deaths in one week or another), "contrasted to 83.79% of respondents on the linear scale"; log viewers also predicted worse and expressed different policy preferences. [E]
- Pies are acceptable but narrow: [E]
  - Skau & Kosara (EuroVis 2016, plus Kosara 2019): people read pies by area and arc length, not angle; angle-only charts performed "considerably worse" than area-only or arc-only charts; area fits responses best, angle second.
  - Donuts are therefore not worse than pies. Exploded, elliptical and 3D pies all increase error.
- Weber's law: the just-noticeable difference is proportional to magnitude, which is why aligned bars beat unaligned stacked segments. [E]
- Stevens' power law: see [Formulas](#formulas). [E]
- Preattentive attributes (Healey & Enns 2012): hue, intensity, size, orientation and motion pop out. Use one highlight against grey context; two or more simultaneous pop-out channels cancel each other. [E]
- Gestalt: proximity and common region drive grouping, so place a legend next to its series and group related dashboard cards in a shared container ([dashboard types](dashboards.md#dashboard-types-and-templates)). [C]
- Dual axes: the Analysis Function and the ONS "Dueling with axis" post show rescaling either axis can manufacture or erase correlation; Isenberg et al. (2011) found dual-scale charts costly to read. [E]
- 3D: perspective distorts length, angle and area (Kosara 2019's projected pies). [E]
- Animated transitions: staged, object-constant transitions beat static jumps (Heer & Robertson 2007); see [motion](motion.md#choreography). [E]
- Evidence-backed summary: perception ranking, truncation effects, log-scale comprehension gap, area/arc reading of pies, area-scaled bubbles, the dual-axis problem, embellishment and memorability. [E]

## Scales

- Linear is the default for consumer apps. Offer log as an explicit toggle for experts (price charts, latency, growth rates), with the scale named in the axis label. [E]
- Use log for multiplicative change, data spanning ≥2 orders of magnitude, or growth rates. [C]
- Log axes: tick at 1, 10, 100 or 1-2-5, and title the axis "(log scale)". Never use log for bars (there is no zero). [C]
- Symlog handles data crossing zero (Recharts 3 added it). Sqrt scales are for area encodings. [C]
- Time scales: use true time scales with irregular spacing, not category axes. Show gaps and handle DST (days of 23 or 25 hours). [C]
- Operational data: display time in the user's time zone with the zone labelled; align buckets to calendar boundaries. [C]

## Binning

- Always test 2-3 bin widths; distribution shape is sensitive to bin choice, so expose a bin control in analytical tools. [C]
- Bin-width and bandwidth formulas are in [Formulas](#formulas); compute with `python3 scripts/chart_math.py`.

## Formulas

All are computed by `python3 scripts/chart_math.py` (nice ticks, rounding, lie factor, bins).

| Formula | Definition | Ev |
|---|---|---|
| Nice numbers (Heckbert, *Graphics Gems* 1990) | Round the range to 1, 2 or 5 × 10ⁿ. `niceStep = nice(range/(n−1))`, where `nice(x)` picks a fraction f of x/10^⌊log₁₀x⌋ from {1, 2, 5, 10}. `min = floor(lo/step)·step`, `max = ceil(hi/step)·step` | C |
| Data-ink ratio (Tufte 1983) | data-ink / total ink; maximise within reason | C |
| Lie factor (Tufte) | LF = (size of effect shown in graphic) / (size of effect in data), effect = \|second − first\| / first. Aim for 0.95 < LF < 1.05. Example: a bar axis starting at 34% shows 35→40% as a 6× visual increase (heights 1 → 6, effect 500%) against a data effect of 14.3%, so LF ≈ 35 | C |
| Bubble radius | r = r_max·√(v / v_max). Scaling radius linearly makes 2× the value look about 4× bigger. Flannery's apparent-magnitude correction (r ∝ v^0.57) exists in cartography; in apps keep pure area scaling with a size legend | E |
| Stevens' power law | perceived = k·stimulusᵃ, with a ≈ 1.0 for length, ≈ 0.7 for area, ≈ 0.6 for volume | E |
| Banking to 45° | H/W = (Ry/Rx) / median\|sᵢ\| (see [Aspect ratio and banking](#aspect-ratio-and-banking)) | E |
| Histogram bin width | Sturges: k = ⌈log₂ n⌉ + 1 (oversmooths when n is large). Scott: h = 3.49·σ·n^(−1/3). Freedman–Diaconis: h = 2·IQR·n^(−1/3), robust, the best default | C |
| KDE bandwidth (Silverman) | h = 0.9·min(σ, IQR/1.34)·n^(−1/5) | C |
| Percent change vs percentage points | Δ% = (new − old)/\|old\| × 100. For rates, Δpp = new% − old%. "Conversion rose from 4% to 5%" is +1 pp, or +25% | C |
| Index to 100 | Iₜ = 100·vₜ / v₀. Compares growth of series with different magnitudes instead of dual axes; draw the 100 gridline emphasised (ONS) | C |
| Largest remainder rounding | 1. Floor each share×100 (or ×10ᵈ). 2. deficit = 100 − Σfloors. 3. Give +1 to the `deficit` items with the largest fractional remainders | C |

Largest-remainder percentages that sum to 100 (JS, verbatim): [C]

```js
// Largest-remainder percentages that sum to 100
function roundTo100(values, decimals = 0) {
  const k = 10 ** decimals, total = values.reduce((a, b) => a + b, 0);
  const raw = values.map(v => v / total * 100 * k);
  const fl = raw.map(Math.floor);
  let deficit = 100 * k - fl.reduce((a, b) => a + b, 0);
  raw.map((r, i) => [r - fl[i], i]).sort((a, b) => b[0] - a[0])
     .slice(0, deficit).forEach(([, i]) => fl[i]++);
  return fl.map(x => x / k);
}
```

## Number formatting in charts

Locale-aware number, date and currency rules for UI copy live in [ux-writing](ux-writing.md#numbers-dates-currency-and-units); these are the chart-specific rules.

- One formatter per axis, with consistent decimals across all ticks: "0, 0.5, 1.0, 1.5", not "0, 0.5, 1, 1.5". [C]
- Use locale compact notation (Intl gives "1.2K" in en-US). The SI prefix "k" suits scientific or engineering contexts; the FT and The Economist use "bn" and "m". Pick one and tokenise it. [C]
- Use the true minus sign U+2212 in labels. Finance tables may use parentheses for negatives. [C]
- 2-3 significant figures on ticks; full precision in tooltips and tables. [C]
- Show uncertainty as "±" or "95% CI". [C]
- KPI cards for rates show pp ([delta logic](dashboards.md#kpi-cards-and-delta-logic)). [C]

Axis formatter and percentage-point formatter (JS, verbatim): [C]

```js
// Axis formatter: compact, consistent decimals, true minus, unit suffix
const fmtAxis = (locale, {unit, style='decimal', currency, maxFrac=1}={}) => {
  const nf = new Intl.NumberFormat(locale, {notation:'compact', style, currency,
             maximumFractionDigits:maxFrac, minimumFractionDigits:0});
  return v => nf.format(v).replace('-', '−') + (unit ? ' '+unit : '');
};
const pp = (d, locale) => new Intl.NumberFormat(locale,{signDisplay:'exceptZero',
             maximumFractionDigits:1}).format(d).replace('-', '−') + ' pp';
```

## Accessibility

Accessibility is now partly a default but still not automatic. Full requirements: [accessibility](accessibility.md#charts-and-data).

| WCAG SC | Chart requirement | Ev |
|---|---|---|
| 1.1.1 | Short alt (chart type + data + takeaway, e.g. the CFPB pattern) + long description or table | P |
| 1.3.1 | A real `<table>` equivalent (toggle or adjacent) | P |
| 1.4.1 | Colour never the only encoding: direct labels, shapes, dash patterns, ECharts `aria.decal` | P |
| 1.4.3 / 1.4.11 | Text 4.5:1; marks and axes 3:1 (colour report) | P |
| 1.4.13 | Tooltips dismissible, hoverable, persistent | P |
| 2.1.1 / 2.4.7 | Keyboard reach to the data (arrow keys), visible focus | P |
| 4.1.2 | Interactive marks expose name/role/value | P |

- Canvas libraries (Chart.js, ECharts' default renderer) need a fallback table or summary. [P]
- Recharts 3 adds keyboard arrow navigation by default; a Safari bug (#8047) scrolled the page during arrow navigation until a fix PR. [P]
- Swift Charts provides VoiceOver labels and Audio Graphs automatically. [P]
  - Custom charts implement `accessibilityChartDescriptor` (`AXChartDescriptor`: title, summary, axes, series). [P]
  - Apple's label pattern: succinct, contextual value first ("June 1, 36 pancakes"). Source is WWDC22 transcripts; recheck HIG wording before quoting. [P]
- Observable Plot emits `aria-label`s on `<g>` elements that lack a role, which axe flags and screen readers ignore. [P]
- Static SVG: `role="img"` plus `aria-labelledby` (title + desc). [P]
- Explorable SVG: `role="graphics-document"` with `graphics-symbol` marks and roving tabindex. Screen-reader support for these roles is uneven, so always pair with a table. [P]
- Keyboard and structure navigation: Highcharts' accessibility module (commercial), Data Navigator, Olli tree navigation. [P]
- Audit with Chartability (Elavsky): POUR + CAF (Compromising, Assistive, Flexible); see [testing tools](accessibility.md#testing-tools). [C]
- Generate a data summary: range, trend, max/min and last value. [C]
- Dark mode: re-tune palettes ([color](color.md#dark-themes)) and keep gridlines subtle. [C]

Accessible SVG chart skeleton (verbatim): [C]

```html
<figure class="chart">
  <svg role="img" aria-labelledby="t1 d1" viewBox="0 0 640 320">
    <title id="t1">Weekly active users rose 18% in Q3</title>
    <desc id="d1">Line chart, Jul–Sep 2026, weekly. From 41.2K to 48.6K; low 39.8K (Jul 14); peak 49.1K (Sep 22).</desc>
    <g aria-hidden="true"><!-- gridlines, axes, line path --></g>
  </svg>
  <figcaption>Source: product events, sample data · Updated 29 Oct 2026
    <button aria-expanded="false" aria-controls="tbl1">Show data table</button></figcaption>
  <table id="tbl1" hidden><caption>Weekly active users, Q3 2026</caption>…</table>
</figure>
```

## Libraries

Library facts (as of Oct 2026). Which library suits which stack and host: [chart style catalog, How to use](catalog-chart-styles.md#how-to-use).

Changes the skill must reflect: [P]
- Recharts 3.0.0 (23 June 2025) is "accessible by default": `accessibilityLayer` is on for all polar and cartesian charts, so users can tab in and navigate with arrow keys.
- ECharts 6.0 (30 Jul 2025) ships a new default theme with the legend at the bottom, broken axes, beeswarm and jitter.
- Fluent v9 `@fluentui/react-charts` became stable in March 2025.
- Shopify's Polaris Viz is deprecated and archived.
- Vercel acquired Tremor on 22 January 2025 and released all Tremor components, including Blocks and Templates, as free and open source under MIT.
- Swift Charts added `Chart3D`/`SurfacePlot` in iOS 26.
- Vico is now Compose-Multiplatform-first; its views module receives only critical fixes.

| Library | Render | License | Accessibility | Status / notes | Defaults to override | Ev |
|---|---|---|---|---|---|---|
| Recharts 3 | SVG (React) | MIT | `accessibilityLayer` **on by default** since 3.0 (arrow keys, ARIA); Safari arrow-key page-scroll bug #8047 reported on 3.10.1, fix PR #8049 | v3 rewrote state; added symlog, `width="auto"` Y axes, tooltip/legend portals; base of shadcn/ui Charts, Mantine Charts | animation ~1.5 s; legend bottom; no table fallback | P |
| Chart.js 4 | Canvas | MIT | Canvas: needs fallback content/table | Stable; fast for ~10k points | bar 0.8×0.9 OK; line width 3 → 2; points 3 → hide; disable animation on refresh | P |
| ECharts 6 | Canvas/SVG | Apache-2.0 | `aria` auto-description + decal patterns | 6.0.0 released 2025-07-30; new theme (legend at bottom; `v5` theme for old look); broken axis, beeswarm, jitter, chord, matrix layout, anti-overlap axis labels on by default; 6.1 adds axis label index | legend → top; turn on `aria`; `sampling: 'lttb'` for large lines | P |
| D3 7 | SVG/Canvas | ISC | Manual | Low-level primitives | — | P |
| Observable Plot | SVG | ISC | Root `ariaLabel`/`ariaDescription`; per-mark `ariaLabel` channel; but role-less `<g aria-label>` is flagged by axe | Grammar of graphics; good defaults | set root aria; `ariaHidden` on decoration | P |
| Vega-Lite | SVG/Canvas | BSD-3 | ARIA descriptions | Declarative JSON | — | P |
| Highcharts | SVG | Commercial | Leader: keyboard nav, sonification, table export | Paid licence | — | P |
| Tremor | SVG (Recharts) | MIT (since Vercel acquisition Jan 2025) | Inherits Recharts | Tailwind dashboards | — | P |
| Fluent `@fluentui/react-charts` (v9) | SVG (D3) | MIT | Keyboard/NVDA fixes in changelog | Stable since Mar 2025; v9.3.x patching through Oct 2026; PolarChart, reference lines, Plotly-schema support | — | P |
| Carbon Charts | SVG (D3) | Apache-2.0 | 3:1 axes, accessible palettes | React/Angular/Vue/Svelte; flow building blocks (no layouts) | — | P |
| uPlot | Canvas | MIT | Minimal | ~100k+ points time series | — | P |
| Swift Charts | Native | Apple | Auto VoiceOver labels + Audio Graphs | iOS 16+; vectorized/function plots (WWDC24); `Chart3D`, `SurfacePlot` in iOS/macOS/visionOS 26 (WWDC25) | — | P |
| Vico | Compose/Views | Apache-2.0 | Limited; add semantics yourself | Compose Multiplatform (Android, iOS, desktop, web); views module critical-fixes only; `compose-glance` widgets; releases through Aug 2026 | — | P |
| Polaris Viz | SVG | Custom MIT-based | — | **Deprecated & archived** ("lack of external use and cost to support"); archive date reported inconsistently on GitHub (2025 vs 2026) | Don't adopt | P |

- Library defaults change: Recharts' animation duration, ECharts' bar gaps and Chart.js line/point sizes are quoted from current documentation or common knowledge of the v3/v6/v4 APIs. Re-check on upgrade; ECharts 6 changed its theme and legend placement. [U]
- Polaris Viz archive date: GitHub pages show conflicting dates (June 2025 and July 2026); the deprecation itself is certain. [U]
- Null vs zero handling: Fluent's v9 changelog shows even libraries "replace invalid values with 0"; test this in the chosen library ([states](dashboards.md#chart-and-widget-states)). [P]
- Sources: Material 3 and Atlassian data-viz guidance is thin; some "2026 accessible tooling" round-ups found online are secondary blogs; library accessibility claims rest on the libraries' own docs and issue trackers. [U]

## Design-system guidance compared

- Design systems agree on more than they differ: light-grey gridlines on one axis only and few of them; units in the axis title or tick labels; sorted categorical bars; no dual axes; axes at 3:1 contrast (Carbon); a title that states the insight (IBM); a data table alternative. [P]
- They differ on defaults such as legend position, palette and bar gap, which is what [tokens](#chart-tokens) are for. [P]

| Spec | Carbon | Material (M2) | Fluent / Microsoft | Atlassian | GOV.UK Analysis Function / ONS | SLDS | Apple | Ev |
|---|---|---|---|---|---|---|---|---|
| Zero baseline | Bars/areas yes; lines may crop | Area zero when >1 series | — | — | Bars never broken; lines may break with symbol | "Do use a zero baseline" | Bars fixed at 0 | P |
| Gridlines | Sparingly; axes 3:1 | — | Thin, light grey | — | ≤10 light grey (ONS 6–10 desktop, 3–6 mobile); time axes ticks only | — | Tailor density | P |
| Series limits | — | Area ≤8 series | — | 5–6 categorical colours | Small multiples same scale | Sort ordinal | Familiar forms | P |
| Labels / legend | Tooltip repeats both axis values; title = insight (IBM) | Vary line texture | Line-segment legend markers | — | Direct labels; horizontal text | — | Summarise main message | P |
| Dual axes | — | — | — | — | Not recommended | — | — | P |
| Accessibility | Accessible palettes, axes | — | Stage axis changes before data | Status colour + other cues | Accessible charts checklist; data download | Colour-safe theme (WCAG 2.0) | Audio Graphs, labels, Increase Contrast | P |

- Status: Material 3 has no dedicated data-viz guidance comparable to M2's page; Atlassian's public guidance is mainly colour (single brand colour, about 5-6 categorical colours). Treat both as thin and fill gaps from Carbon and ONS. [P]
- Apple column rests on WWDC22 session transcripts: the HIG "Charts" and "Charting data" pages render client-side and could not be fully verified. Recheck HIG wording before quoting. [U]

## Misleading charts

Mistake catalogue (Cairo, *How Charts Lie*; Tufte; Bergstrom & West, *Calling Bullshit*).

| Mistake | Fix | Ev |
|---|---|---|
| Truncated bar axes | Bars and areas start at zero ([Axes and ticks](#axes-and-ticks)) | E |
| Dual-axis false correlation | Index to 100, stacked panels or connected scatter ([notes](#chart-specific-notes)) | E |
| 3D/perspective distortion | Flat 2D marks | E |
| Radius-scaled bubbles (lie factor ≈ ratio² for doubled values) | Scale by area ([Formulas](#formulas)) | E |
| Uneven time intervals on a category axis | True time scale ([Scales](#scales)) | C |
| Cherry-picked windows | Offer 1Y/5Y/Max presets | C |
| Cumulative charts that hide declines | Show per-period values too | C |
| Pies summing to more than 100% | Parts must sum to 100% ([largest remainder](#formulas)) | C |
| Rainbow/jet ramps for sequential data | Monotonic-lightness sequential ramp ([color](color.md#role-by-role-guidance)) | C |
| Raw-count choropleths | Normalize per capita or area; choropleth of rates | C |
| Stacked areas read as individual series | Small-multiple lines, or limit to ≤4 layers where the total matters | C |
| Smoothing that hides variance | Linear lines ([Lines and points](#lines-and-points)) | C |
| Missing uncertainty | Error bars, CI band, fan chart | C |
| Inverted axes, such as the Reuters 2014 Florida "Stand Your Ground" chart, where the inverted y-axis made a rise in gun deaths look like a fall | Keep the conventional direction (up = more) | C |
| Unlabelled log scales | Name the scale in the axis title ([Scales](#scales)) | C |
| Percent vs percentage-point confusion | Use pp for rates ([Formulas](#formulas)) | C |
| Survivorship in dashboards, e.g. retention computed only on active accounts | Include all accounts in the denominator ([KPI cards](dashboards.md#kpi-cards-and-delta-logic)) | C |

## Chart tokens

Most conventions (bar gaps, gridline counts, line weights, rounded corners, legend position, sparkline size) are set as tokens, not taught as dogma; the defaults below are recommendations, not findings. [C]

Palette rules (kept in [color](color.md#role-by-role-guidance)): categorical ≤8 hues varied in lightness (Okabe-Ito: #E69F00, #56B4E9, #009E73, #F0E442, #0072B2, #D55E00, #CC79A7, #000000); sequential with monotonic lightness (Viridis, Cividis, single-hue OKLCH); diverging as two hues through a neutral midpoint (blue–gray–orange beats red–green); marks ≥3:1, with labels or patterns added. [C]

Chart spec tokens (DTCG, verbatim; template also in `assets/tokens.template.json`): [C]

```json
{
  "chart": {
    "axis":   { "color": {"$value":"{color.neutral.500}"}, "width": {"$value":"1px"},
                "tickCount": {"desktop":{"$value":6}, "mobile":{"$value":4}},
                "label": {"font":{"$value":"{font.data.label}"}, "rotate":{"$value":0}} },
    "grid":   { "color": {"$value":"{color.neutral.200}"}, "width": {"$value":"1px"},
                "axis": {"$value":"y"}, "zeroLine": {"color":{"$value":"{color.neutral.600}"}} },
    "mark": {
      "line":  { "width": {"$value":"2px"}, "widthContext": {"$value":"1.25px"}, "widthHighlight": {"$value":"3px"},
                 "curve": {"$value":"linear"}, "forecastDash": {"$value":"4 4"} },
      "bar":   { "bandPadding": {"$value":0.3}, "groupGap": {"$value":"2px"}, "radius": {"$value":"2px"}, "radiusEnd": {"$value":"data-end"} },
      "point": { "radius": {"$value":"3.5px"}, "hitRadius": {"$value":"22px"}, "opacityDense": {"$value":0.5} }
    },
    "tooltip":    { "mode": {"$value":"shared-x"}, "dismiss": {"$value":"esc"}, "font": {"$value":"{font.data.tooltip}"} },
    "annotation": { "color": {"$value":"{color.neutral.700}"}, "dash": {"$value":"4 3"}, "band": {"$value":"{color.neutral.100}"} },
    "palette":    { "categorical": {"$value":"{color.data.categorical}"}, "sequential": {"$value":"{color.data.sequential}"},
                    "diverging": {"$value":"{color.data.diverging}"}, "highlight": {"$value":"{color.data.categorical.1}"},
                    "context": {"$value":"{color.neutral.300}"} },
    "motion":     { "enter": {"$value":"{motion.chart.enter}"}, "update": {"$value":"{motion.chart.update}"}, "refresh": {"$value":"none"} },
    "font":       { "tick": {"$value":"{font.data.label}"}, "value": {"$value":"{font.data.numeric}"}, "title": {"$value":"{font.heading.sm}"} },
    "sparkline":  { "height": {"$value":"24px"}, "width": {"$value":"2px"}, "lastPoint": {"$value":"2.5px"} },
    "size":       { "minWidth": {"$value":"280px"}, "minHeight": {"$value":"160px"}, "aspect": {"$value":"16/9"} }
  }
}
```

## Chart QA checklist

Also referenced from [critique rules](rules-critique.md#chart-qa). [C]

1. **Truth:** LF ≈ 1; bars and areas at zero; bubbles area-scaled; no dual axes; window justified; uncertainty shown where estimated.
2. **Labels:** active title, metric + unit + period subtitle, source + "Updated" footer, direct labels, consistent decimals, U+2212 minus.
3. **Colour:** palette tokens only, ≤8 categories, CVD-checked, colour never the sole encoding.
4. **Contrast:** marks and axes 3:1, text 4.5:1.
5. **Accessibility:** alt/summary, data table, keyboard reach, dismissible tooltips.
6. **States:** loading, empty, error-with-retry, partial, null ≠ 0, partial current period marked.
7. **Mobile:** ≤4 ticks, horizontal bars, tap-to-inspect, 44pt targets.
8. **Performance:** downsample above ~2× pixel width in points; canvas above ~5k marks; no re-animation on refresh.
