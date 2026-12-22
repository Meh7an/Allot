# Allot for macOS design spec

## Status

| Field | Value |
|---|---|
| State | locked |
| Locked on | 2026-12-21 |
| Skill version | 1.0.0 |
| Produced by | design-wizard, wizard mode, on Claude Code with a Design canvas |
| Decision log | `design/macos/_archive/decision-log.yaml` (29 records, 21 active) |
| Canvas | https://claude.ai/artifact/L1tDAwLhZS9sDwu4GxrZun (private to Mehran; sources in `design/macos/screens/` and `design/macos/_archive/previews/`) |

Load before designing or coding anything for the macOS app:

- Tokens: `design/macos/tokens/tokens.json`, `tokens.dark.json`, `tokens.hc.json`, `tokens.css`
- Rules in force: `design/macos/references/rules-hard-floor.md`, `rules-anti-slop.md`, `rules-critique.md`, `accessibility.md`
- In-scope knowledge: `ux-writing.md`, `platforms.md`, `data-viz.md` in `design/macos/references/`
- Chosen modules (in `design/macos/references/`): `platform.desktop-pro`, `platform.multi-platform` (catalog-platform-strategies.md), `a11y.aa-plus` (catalog-a11y-levels.md), `nav.sidebar-content` (catalog-navigation-models.md), `style.fluent-2` (catalog-styles-platform.md), `color.tonal-brand` (catalog-color-strategies.md), `layout.calm` (catalog-layout-personalities.md), `depth.platform-glass` (catalog-depth-recipes.md), `motion.b-calm` (catalog-motion-kits.md), `components.native` (catalog-component-foundations.md), `voice.plain` (catalog-voices.md)

Precedence: Mehran's brief, then this spec, then `design/settings/DESIGN.md` for the Settings key catalog, copy and apply model (still in force except where this spec supersedes it), then the skill defaults. The hard floor is not waivable.

Scope: every macOS surface in `apps/macos`. The Windows, GNOME and KDE panels are out of scope and keep their own designs.

## Brief

- **Subject:** Allot's macOS app: the menu bar item and its right-click menu, the flyout panel, the Settings window (7 pages), alerts, sheets, notifications and the first-run card.
- **Audience:** developers who run several Claude Code sessions on one Mac; expert; glance at the panel for seconds.
- **Single job:** when a Claude session runs heavy jobs, see at a glance what runs and what waits, and stop or remove one.
- **Platform:** native macOS app, SwiftUI views in AppKit hosts, AllotKit package for view models; Rust daemon `allotd` behind it.
- **Register:** native product UI (low variance, high craft).
- **Mehran's words:** "we have used old API and features. we need to stick to the latest fluent designs." Interpreted, and confirmed at S2, as his GrouPN approach: a Fluent 2 content layer on native macOS 26 and 27 controls with Liquid Glass.
- **Constraints:** feature parity (every piece of information and every action of today's Mac app stays); light, dark and Increase Contrast; macOS 14 stays the minimum.

### Assumptions

- English only (assumed; the app has no localization today).
- macOS 27 Golden Gate is the current release (shipped autumn 2026). It keeps Liquid Glass and adds a user glass-opacity setting, more consistent corner radii and menus that hide item symbol images by default. Checked in the M0.2 glass spike (2026-12-22): the glass opacity setting (Appearance > Liquid Glass) and the hidden menu images are confirmed, the corner radii claim was not found and nothing depends on it.
- The AppKit app lifecycle (`AppDelegate`, `LSUIElement`) stays; no switch to a SwiftUI `App` with scenes.

## Decisions

Generated from `design/macos/_archive/decision-log.yaml` (active records only).

| Stage | ID | Decision | Value | Reason | Door | Decided by | Date |
|---|---|---|---|---|---|---|---|
| S0 | D001 | Intake and context scan | `brief` | Mehran started the run with the brief as given; no correction. | two-way | user | 2026-12-21 |
| S1 | D002 | Product framing and primary job | `frame.glance-and-stop` | The brief names one job and one audience; the redesign keeps today's scope. | one-way | auto | 2026-12-21 |
| S2 | D003 | Platform and surface strategy | `platform.desktop-pro+platform.multi-platform` | Mehran picked A and locked it; keeps the Windows panel's meaning with a native Tahoe and Golden Gate feel, as in GrouPN. Stay on 14 so no user loses updates. | one-way | user | 2026-12-21 |
| S3 | D004 | Accessibility and inclusion level | `a11y.aa-plus` | Mehran's pick; macOS 27 lets users make glass fully clear, and the app already ships Increase Contrast colors. | one-way | user | 2026-12-21 |
| S4 | D005 | Scope and feature layers | `scope.parity` | The brief requires feature parity with today and with the other panels. | one-way | auto | 2026-12-21 |
| S5 | D006 | Core flow | `skipped` | A restyle keeps today's flows; no flow is in question. | two-way | auto | 2026-12-21 |
| S6 | D021 | Information architecture and navigation | `custom.own-glass-panel` | Corrects the module id of D007 (nav.sidebar-content); Mehran picked the own panel (keeps Stay open and Pin without a new dependency) and a sidebar for Settings (room to grow, System Settings feel, edge to edge on macOS 27). | one-way | user | 2026-12-21 |
| S7 | D023 | Key screens and layouts (flyout) | `custom.card-per-job` | Kept after change D021 (module id fix). Mehran's pick; same grouping as the Windows, GNOME and KDE panels. | two-way | auto | 2026-12-21 |
| S8 | D024 | Disclosure strategy | `disclosure.balanced` | Kept after change D021 (module id fix). Today's layers already match an expert audience; parity keeps them. | two-way | auto | 2026-12-21 |
| S9 | D010 | Style direction | `style.fluent-2` | S2 locked the GrouPN approach; Allot's existing tokens are the content layer. | two-way | auto | 2026-12-21 |
| S10 | D011 | Color | `custom.accent-on-controls` | Mehran's pick; native, follows the user's accent, while state keeps Allot's hues as in GrouPN. | two-way | user | 2026-12-21 |
| S11 | D012 | Typography | `custom.apple-styles-scaled` | Mehran's pick; Mac-native sizes, keeps the Text Size setting for parity. | two-way | user | 2026-12-21 |
| S12 | D025 | Spacing and density | `layout.calm` | Kept after change D021 (module id fix). Today's handoff spacing already is calm on a 4 pt grid; S7 kept the card layout. | two-way | auto | 2026-12-21 |
| S13 | D026 | Radius and depth (Liquid Glass amount) | `custom.glass-frame-and-controls` | Kept after change D021 (module id fix). Mehran chose glass buttons too (the GrouPN code look); one container limits glass on glass to a single merged layer. | two-way | auto | 2026-12-21 |
| S14 | D015 | Iconography and the menu bar mark | `custom.mark-shape` | Mehran's pick; monochrome template adapts to every menu bar and carries state by shape. | two-way | user | 2026-12-21 |
| S15 | D016 | Motion | `motion.b-calm` | Mehran's pick; motion only on state changes, as in today's handoff and GrouPN. | two-way | user | 2026-12-21 |
| S16 | D027 | Components and states | `custom.bullet-bars` | Kept after change D021 (module id fix). Mehran's pick; keeps the Windows reading of used against reserved. | one-way | auto | 2026-12-21 |
| S17 | D028 | Copy voice | `voice.plain` | Kept after change D021 (module id fix). The copy already follows the approved rules; parity keeps the words. | two-way | auto | 2026-12-21 |
| S18 | D019 | Data visualization | `chart.bullet-and-sparkline` | The only charts are the meters chosen at S16. | two-way | auto | 2026-12-21 |
| S19 | D020 | Handoff format | `handoff.code-first` | The code session plans milestones from the repository. | two-way | auto | 2026-12-21 |
| S20 | D029 | Build, verify and lock | `locked` | Kept after change D021 (module id fix). Mehran asked for the design to be finalized, checked against the floor and handed off. | two-way | user | 2026-12-21 |

Overrides waived by name: none. Superseded: D007 by D021 (module id corrected, same choice); D008, D009, D013, D014, D017, D018 and D022 by D023 to D029 (kept after that change). From `design/settings/DESIGN.md`, D8 (toolbar tabs) is superseded on macOS by D021 (sidebar).

## Foundations

Values live in `design/macos/tokens/`; this section explains them. Token paths below are the DTCG paths (CSS variable = path joined with hyphens).

### Color

The system owns chrome, controls and selection: the system accent (`Color.accentColor`) colors on-state toggles (Stay open, Pin), the Update button and banner tint, switches, selection and focus rings. Allot owns the state layer, which never uses the accent (D011).

| Role token | Light | Dark | Increase Contrast (light) | Use | Contrast, checked |
|---|---|---|---|---|---|
| `semantic.fg.default` | `#1d1d1f` | `#f2f2f2` | same | Text | 12.5 to 16.8 on every card |
| `semantic.fg.muted` | `#5c5c60` | `#aeaeb2` | `#1d1d1f` | Strip, detail, headings, help | 4.87 worst light card, 5.13 worst dark card |
| `semantic.status.running` | `#0a700a` | `#6ccb5f` | `#005a00` | Running icon, bars | 4.60 worst light, 6.87 dark |
| `semantic.status.waiting` | `#8a5300` | `#fce100` | `#6b4000` | Waiting icon, time, dashed bar, over-estimate | 5.36 light, 10.56 dark |
| `semantic.status.benchmark` | `#6f3fb0` | `#c9a8f0` | `#5a2d96` | Benchmark chip, status, stepper | 5.91 light, 6.86 dark |
| `semantic.status.danger` | `#b8281a` | `#ff99a4` | `#a01f12` | Kill confirm text, errors | 4.58 worst light, 6.87 dark |
| `semantic.status.danger-fill` | `#c42b1c` | `#c42b1c` | same | Kill? button (white text 5.66) | n/a |
| `semantic.surface.card` | white 72% | white 7% | white | Job cards over the glass | text sits only on cards |

- Ended (Stopped, Removed) and last-known cards no longer fade with opacity, which dropped their text below 4.5:1: the command turns muted and is struck through (ended), the bar freezes grey, and the banner says "Last known". `endedOpacity` and `lastKnownOpacity` go away.
| `semantic.banner.*` | red 8% fill over the card fill, 30% edge, `#8a1e14` text | `#ffb3bb` text | same | Service banners | passes |

- Two of today's light tokens failed and are fixed: waiting `#9d5d00` (4.45:1) to `#8a5300`, subtle `#8a8a8a` (2.93:1) to the muted role. Running, danger and muted were darkened one step so they pass over glass on a dark wallpaper (worst case card `#dcdce0`).
- 63 pairs checked with the skill's contrast script (light, dark, Increase Contrast, worst-case glass, fills, non-text bars); 0 failures. The list is in `_archive/transcript.md`.
- Meaning never rests on color: each state has an icon and a word; queued bars are dashed; ended cards are struck through and say Stopped or Removed.

### Type, space, shape, motion

- **Type (D012):** system font (SF Pro), SF Mono for commands, session IDs and keys. Panel roles `type.panel.*`: summary 13 semibold, heading 11 semibold, command 12 mono, detail 11, id 11 mono, chip 11, action 12 semibold, small 10, no initials: the process tile shows the process's app icon at 16 pt when there is one, else the SF Symbol `terminal`. Settings roles `type.settings.*`: title 15 semibold, headline 13 semibold, body 13, callout 12, caption 10, key 10 mono. Every role is multiplied by Text Size (`type.scale`: 1.0, 1.18, 1.35) through one helper. Tabular figures for times, sizes and counts.
- **Space (D013):** `layout.calm` on a 4 pt grid. Panel 360 wide, at most 640 tall, padding 10, 6 between cards; card padding 8 12 10 (strip 6 12); header buttons 28; Settings window at least 700 x 470 with a 180 sidebar.
- **Radius (D014):** concentric: panel 22 with padding 10, so cards are 12 (inner = outer minus padding); banner 12, Settings group 10, button 14 (circle), chip 9 (capsule), tile 5, bars 2 and 3. Fallback on 14 and 15: panel 18, card 8, header buttons 28 x 28 squares with radius 6.
- **Depth (D014):** Liquid Glass on the panel frame, clipped to its 22 pt continuous corner, and on the three header buttons, which sit in one `GlassEffectContainer` so they merge rather than stack. Cards, chips, meters and banners are never glass. No custom shadows on content. Reduce Transparency makes the frame opaque and gives the buttons the fallback look.
- **Motion (D016, `motion.b-calm`, amended by the M0.2 spike on 2026-12-22):** the panel appears at once, with no fade or rise, and fades out over 200 ms when it closes, like the system's own menu bar panels; unpinning slides the panel back under its status item over 250 ms. Pin morphs out of Stay open (`glassEffectID` with the matched-geometry transition, a bouncy spring) on 26+, or reveals 0 to 32 pt over 200 ms `cubic-bezier(.1,.9,.2,1)` with a 150 ms fade on 14 and 15; an ended card holds 4 s then collapses over 240 ms `cubic-bezier(.4,0,.2,1)`; bars glide linearly 900 ms per tick, benchmark steps 700 ms, meters 600 ms. Reduce Motion: no morph, slide or glide; instant swap or a 150 ms crossfade. Kill grows into Kill? over 167 ms and back over 120 ms, ease-out, as before the redesign (Mehran, 2026-12-22); no other motion on Remove, menu actions or keyboard navigation.
- **Icons (D015):** SF Symbols everywhere; the only custom drawing is the Allot mark. Menu bar: five template images (`MenuBarIdle`, `MenuBarBusy`, `MenuBarQueued`, `MenuBarBenchmark`, `MenuBarDown`), state by shape. Menus follow macOS 27 and show no item symbols except the system's own.

## Components

Foundation: `components.native` (D017). Native: buttons, toggles, `NSMenu` menus, switches, `Form(.grouped)`, the sidebar `List`, `Table`, sheets, `NSAlert`, user notifications, text fields, steppers, pickers. Their states come from the system.

| Component | Variants | States built | Canvas board |
|---|---|---|---|
| Header glass button (Pin, Stay open, More options) | 28 pt circle of interactive glass; on: glass tinted with the accent and a white symbol; More options opens a native menu 4 pt under itself; fallback (14/15 and Reduce Transparency): 28 x 28 square, radius 6, control fill with a hairline edge, accent fill when on | default, pressed, focus-visible, on, hover where the system draws one; Pin is absent (26+) or collapsed and disabled (fallback) while Stay open is off | FinalComponents, FinalFlyoutLight/Dark, FinalFallbackContrast |
| Job card (strip + row + detail + state bar) | active, over estimate, Kill confirm, stopped, queued (estimate, no estimate, after benchmark, starts next), removed, benchmark (draining, waiting for quiet, running alone, finished), last known (muted text, frozen grey bar) | default, hover on Kill (danger 14% fill), focus-visible, confirm countdown, ended, loading (last known while starting) | FinalComponents, FinalFlyout*, FinalStates |
| Class chip, Auto chip, Benchmark chip | CPU heavy, GPU heavy, Mixed, Light, Custom; Auto outlined with tooltip "Automatic lease"; Benchmark solid with clock | static | FinalComponents |
| Process tile | app icon at 16 pt or SF Symbol `terminal` (decorative); dashed queue number `#1` | static | all cards |
| Kill two-step | Kill (icon) to Kill? (red, 4 s countdown) | press ignored within 300 ms; reverts on timeout, Esc or focus loss | FinalComponents |
| Resize answers (More, Keep, Pin) | small bordered capsules like Remove, under a resized job's bar | native | not on a board; Mehran, 2026-12-22 |
| Benchmark stepper | Drain, Quiet (10 ticks), Run | current, past (35%), upcoming | FinalFlyout*, FinalComponents |
| Resources card | collapsed summary, expanded rows | bullet bars (track, hatched headroom, used fill with GPU share at 45%, reserved tick), Disk row, CPU sparkline, legend | FinalFlyout*, FinalStates |
| Banners | service stopped (with Start Service), needs update, not installed, version unknown, app update (accent) | default, with sub-line (Last known, notes) | FinalComponents, FinalStates |
| First-run card | Welcome to Allot, Launch at login switch, Done | default | FinalStates |
| Empty and idle | header "Idle", Idle line with IDs and usage, Recently finished list | empty | FinalStates |
| Loading | "Starting service…" with spinner, dim mark | loading | FinalStates |
| Error | service stopped banner, last-known jobs in muted text with frozen bars, red warning glyph in the header | error | FinalStates |
| Settings row | label, help, key in mono, control; live sentence; reset per design/settings | as design/settings section 3 | FinalSettingsAdmission |
| Settings sheet | edit class or rule | default, error per design/settings | FinalSettingsSizesSheet |
| Undo toast (Settings) | message with Undo | default | unchanged from today, restyled to a rounded rectangle with a 12 pt radius on regular material |

## Patterns

- **Navigation (D021):** the flyout stays Allot's own `NSPanel` (placement under the status item, light dismiss, Stay open, Pin and drag, height follows content, scroll to a notification's row). While pinned, the header drags the panel from its empty space, the summary and the mark. Settings is one window with a sidebar of the 7 pages in the order of `design/settings` D3, always visible, with no button to hide it; each page is one grouped `Form`. It first opens at 720 x 520, then at its saved frame. More options and the right-click menu are native menus.
- **Flow (D006):** unchanged: open, read, Kill with the two-step confirm, Remove, Stay open, Pin, first run, Settings apply model of design/settings D2.
- **Disclosure (D009):** L0 in the flyout, L1 in the menus, L2 in Settings with Advanced groups last.

### Key screens

| Screen | Layout | Board |
|---|---|---|
| Flyout | Header (mark, summary, Pin, Stay open, More options), then Benchmark, Running and Waiting groups of job cards, the Idle line, Resources docked at the bottom; past 640 pt the list scrolls and ends 6 pt above Resources | `screens/FinalFlyoutLight.dc.html`, `FinalFlyoutDark.dc.html` |
| Flyout states | service stopped, starting, first run, idle with update and recent jobs | `screens/FinalStates.dc.html` |
| Fallback and contrast | macOS 14 and 15 fallback; Increase Contrast | `screens/FinalFallbackContrast.dc.html` |
| Menus, alert, notification | right-click menu, More options, Stop the service? alert, running-long notification with Show | `screens/FinalMenusAlerts.dc.html` |
| Settings | sidebar window, Admission page (light); Sizes with the edit sheet (dark) | `screens/FinalSettingsAdmission.dc.html`, `FinalSettingsSizesSheet.dc.html` |

### Scoped exceptions

- Text at 10 and 11 pt (caption, subheadline) is the macOS native scale; the web lint's 12 px minimum does not apply.
- The mockups' extra radii and shadows come from native chrome stand-ins (menus, alert, window controls).
- Glass on glass: the header buttons sit on the glass frame; one `GlassEffectContainer` keeps them a single layer (D014).

## Content

- **Voice (D018, `voice.plain`):** keep every string of today's app word for word (AllotKit view models are the source). Title case for Mac buttons and menu items ("Start Service", "Open Logs", "Quit Allot"); sentence case for labels, help, banners and body. Numbers with tabular figures; durations as `3:06 / ~5:00`; sizes as `4 GB`, `7.8 cores`.
- **New strings:** accessibility labels only: "Pin", "Unpin", "Stay open", "More options", "Kill <name>", "Remove <command>", each meter's value sentence ("CPU 62 percent used, 75 reserved, 15 kept free").
- **Canonical strings:** "2 running · 1 waiting"; "Idle"; "Service stopped · commands run unchecked"; "Starting service…"; "Stops cargo and its child processes"; "Stopped · Claude was notified"; "starts next · ~1 min"; "Welcome to Allot"; "Stop the service?"; "<command> is running long".

### Content needed

None. The design uses no imagery, logos or invented figures; all numbers on the canvas are sample data labelled as such by context (session IDs, cores, sizes).

## Data visualization

- **Charts (D019):** bullet bars for CPU, RAM, GPU and VRAM (used, reserved tick, hatched kept-free headroom, the GPU's share of RAM lighter), a Disk bar, and a 24-sample CPU sparkline, one sample a second, labelled "CPU, 24 s". Bars start at zero; the sparkline's range is fixed at 0 to 100%.
- **Alternative:** each meter's accessibility value states used, reserved and kept free in words; the collapsed Resources header repeats the numbers.

## Accessibility

- **Level (D004):** `a11y.aa-plus`. WCAG 2.2 AA gates every pair; primary text aims for 7:1.
- **Contrast:** 63 pairs pass (see Color). Increase Contrast: muted becomes ink, borders 1.5 pt solid, darker state colors (`tokens.hc.json`). Increase Contrast in dark keeps dark values with solid borders.
- **Transparency:** text never sits on clear glass; cards, and banners under their tint, are 72% white (7% in dark) and become solid white under Increase Contrast. Reduce Transparency makes the frame opaque and the buttons take the fallback look, live when the setting changes. macOS 27's glass opacity setting is respected by using system glass only.
- **Keyboard and focus:** today's order holds (Stay open, More options, each card's action top to bottom, the Resources header); every control keeps the system focus ring (solid accent, 3:1 or more against the glass; the mockups draw it 2 pt solid with a 2 pt gap); Kill? takes focus and Esc reverts it. Pin exists only while Stay open is on, and is hidden from assistive tech otherwise.
- **Targets:** header and row buttons 28 pt; minimum hit area 24 pt.
- **Motion:** Reduce Motion as in Foundations.
- **Not color alone:** icon plus word per state; dashed queue bars; struck-through ended commands.
- **Test notes for the code session:** VoiceOver names on glass buttons, the Pin reveal hidden from assistive tech while Stay open is off, Increase Contrast and Reduce Transparency on 26 and 27, the fallback on a macOS 14 or 15 machine.

## Handoff

Format `handoff.code-first` (D020). The code session plans milestones from this section. No Swift was changed in the design session.

### macOS 26 and 27 API mapping with fallbacks

| Need | macOS 26 and 27 | macOS 14 and 15 fallback |
|---|---|---|
| Panel frame glass | AppKit `NSGlassEffectView` (`cornerRadius` 22, content in its `contentView`, never added as a subview) inside a plain layer-backed view with `cornerRadius` 22, `cornerCurve = .continuous` and `masksToBounds`, which is the panel's content view; it hosts today's two `NSHostingView`s. Unclipped glass showed a dark square rim at the corners on 27. Not `effectIsInteractive` (27 SDK only) | `NSVisualEffectView` `.popover` material, radius 18 |
| Header buttons | plain `Button`s (label framed 28 x 28 with `.contentShape(Circle())`) with `.glassEffect(Glass.regular.interactive(), in: Circle())`; on state `Glass.regular.tint(.accentColor).interactive()`; all three in `GlassEffectContainer(spacing: 4)`. More options is the same button opening an `NSMenu` 4 pt under itself. Not `.buttonStyle(.glass)` or `.glassProminent`: on 27 they drew a rounded square and a 23 x 13 menu | a custom `ButtonStyle`: 28 x 28, radius 6, control fill with a hairline edge, accent fill when on, 4 apart; More options the same button with the `NSMenu` |
| Pin reveal | `.glassEffectID("pin", in: namespace)` with `.glassEffectTransition(.matchedGeometry)` inside the container, animated with a bouncy spring on the Stay open change | today's width reveal (`Tokens.reveal`, 200 ms) |
| Reduce Transparency | `NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency` and `NSWorkspace.accessibilityDisplayOptionsDidChangeNotification` feed one switch in `Theme/Glass.swift`: an opaque frame (`windowBackgroundColor`, radius 22) and the fallback buttons, swapped live | same, radius 18 |
| Increase Contrast | per-appearance colors (today's `Color(light:dark:lightContrast:darkContrast:)`) with the `tokens.hc.json` values; `colorSchemeContrast` for 1.5 pt borders | same |
| Settings sidebar | `NavigationSplitView` with a sidebar `List(selection:)` of the 7 pages, `.navigationSplitViewColumnWidth(180)`, hosted in today's `NSWindow`; the system draws the glass sidebar (edge to edge on 27) | same API; sidebar draws with the 14/15 material |
| Settings pages | `Form` with `.formStyle(.grouped)` | same |
| Menus | `NSMenu`; set no item images (27 hides symbol images by default; Settings… keeps the system's) | same |
| Stop Service alert | `NSAlert`; set `hasDestructiveAction = true` on the `NSButton` that `addButton(withTitle:)` returns for Stop Service (`NSAlert` has no such property) | same |
| Type | one font helper with the `type.panel.*` and `type.settings.*` roles times Text Size | same |

The M0.2 glass spike (2026-12-22) checked every name above against Apple's documentation and compiled it against the macOS 26.5 SDK (CI's) and the 27.3 SDK, with deployment target 14.0, for arm64 and x86_64.

### Per-file changes in `apps/macos`

| File | Change |
|---|---|
| `project.yml` | Keep deployment target 14.0; build with the macOS 26 or 27 SDK (Xcode with the 26+ SDK) so the glass APIs compile behind `#available(macOS 26, *)`. No new package. |
| `Allot/Sources/Theme/Tokens.swift` | Replace values with the tokens: new state colors (running `#0a700a`, waiting `#8a5300`, danger text `#b8281a`, muted `#5c5c60` / `#aeaeb2`), card 72% white, radii (panel 22 or 18 fallback, card 12 or 8 fallback, chip 9, button 14, banner 12), Increase Contrast pairs from `tokens.hc.json`. Rename the font roles to the `type.panel.*` names and sizes (13/11/12/11); keep `TextScale`. Remove tokens that only served the old chrome (`notchDepth` if the notch clip goes, `buttonGap` stays 4). |
| `Allot/Sources/Settings/SettingsFont.swift` | Merge into the same type helper as `Tokens.Font` (one helper for panel and Settings, D012); sizes unchanged. |
| `Allot/Sources/Panel/PanelController.swift` | Swap `NSVisualEffectView` for the clipped `NSGlassEffectView` on 26+ (fallback today's), radius 22 (fallback 18), keep placement, light dismiss, Stay open, Pin, drag and measuring; the panel opens at once and fades out over 200 ms; unpinning slides it back through the animator (the `animate:` form of `setFrame` blocks the button morph); apply Reduce Transparency live. When the frame view is swapped, clear the old glass view's `contentView` and set `translatesAutoresizingMaskIntoConstraints` back to true on the content, which the glass view turns off. |
| `Allot/Sources/Panel/AllotPanel.swift` | Keep the borderless non-activating panel and its window shadow; the clip view shapes the corners. |
| `Allot/Sources/Panel/DragHandle.swift` | No change in behavior; check dragging still works on the glass view. |
| `Allot/Sources/Views/HeaderView.swift` | Header buttons become glass buttons in a `GlassEffectContainer` with the Pin `glassEffectID` morph (26+), today's reveal as fallback; the mark and summary let drags through to the handle; More options becomes a button that opens a native `NSMenu` (Settings…, Stop or Start Service, Open Logs, Quit Allot, Debug items) with no item images. |
| `Allot/Sources/Views/PanelView.swift` | Restyle spacing and radii from tokens; review `NotchClip` and `DockLayout` against the 12 pt card radius and the glass frame (keep the docked Resources card). |
| `Allot/Sources/Views/CardParts.swift` | `CardFrame`: radius 12, card fill 72% / 7%, no border except Increase Contrast; the strip keeps its tone with no bottom rule; the tile shows the process icon or `terminal` instead of initials (`ProcessIcon` in AllotKit); chips 18 tall (Auto with a 1 pt inset ring); Kill and Kill?, Remove (native small bordered capsule) restyled from tokens; ended and last-known cards use muted text, not opacity; state bar becomes a 4 pt capsule inset under the detail line. |
| `Allot/Sources/Views/JobListView.swift` | Group headings (11 semibold, state icon), card spacing 6, Idle line, Recently finished list restyled; no structural change (D008). |
| `Allot/Sources/Views/BodyCards.swift` | Service and update banners (12 pt radius, tokens; update banner tinted with the accent), first-run card restyled; the Start Service, Update, Show in Finder, Release Page, App Management, Open Login Items, Open Notification Settings and Done buttons become native (`.borderedProminent` for the primary one). |
| `Allot/Sources/Views/ResourcesCard.swift` | Keep the bullet bars, drive rows, sparkline and legend (D017); restyle: 6 pt capsule track, hatch from tokens, reserved tick 2 x 14 with a surface ring, legend with swatches for Used, GPU share, Reserved and Kept free; the sparkline sits in the Resources header beside "CPU, 24 s"; collapsed header shows the summary; each meter gets an accessibility value sentence. |
| `Allot/Sources/Views/GlidingFill.swift`, `Motion.swift` | Keep; durations and curves from the motion tokens; confirm every animation checks Reduce Motion. |
| `Allot/Sources/Views/AllotMark.swift`, `DrawingView.swift` | No change (the header glyph and the mark shape stay). |
| `Allot/Sources/StatusItemController.swift` | Right-click menu unchanged in items; no item images (27 default); the Stop Service alert sets `hasDestructiveAction` on its Stop Service button. |
| `Allot/Sources/Settings/SettingsWindowController.swift` | Replace the `NSTabViewController` toolbar tabs with one `NSHostingController` holding a `NavigationSplitView` sidebar (D021); keep the window reuse, frame autosave, per-page sizing becomes a minimum of 700 x 470; window title follows the selected page. |
| `Allot/Sources/Settings/SettingsWindowModel.swift` | `pages` keeps id, label and SF Symbol for the sidebar rows; add the selected page as observable state. |
| `Allot/Sources/Settings/SettingsPage.swift` | Page title from the sidebar; undo toast restyled (rounded rectangle, radius 12, regular material; not glass, since page text scrolls behind it). |
| `Allot/Sources/Settings/PanelPage.swift`, `AllotdPage.swift`, `ServiceSections.swift`, `SizeTableSection.swift`, `RuleListSections.swift`, `PinListSection.swift`, `ChipsEditor.swift`, `SettingRows.swift` | Content unchanged; fonts through the merged helper; group radius 10 from the system `Form`; sheets attach under the title bar (system). |
| `Allot/Sources/Notifications/Notifier.swift` | No visual change (system notifications); strings unchanged. |
| `Allot/Sources/AppDelegate.swift` | Wire Reduce Transparency and Increase Contrast observation if not already reaching the panel; no lifecycle change. |
| `Allot/Sources/CardTicker.swift`, `Diagnostics/MeasureCycle.swift`, `Startup/AppLoginItem.swift`, `Startup/VolumeNames.swift` | No change. |
| `Allot/Assets.xcassets` | Menu bar images unchanged (D015). |
| `AllotKit` | No change to view models or strings; add the meters' accessibility value sentence and the new button labels where the views read them. |
| Docs (`README.md`, `docs/install.md`, `docs/how-it-works.md`) | Minimum stays "macOS 14 or newer on Apple Silicon"; add that Liquid Glass shows on macOS 26 and newer. |

### Suggested milestones for the code session

1. Tokens and the merged type helper (Tokens.swift, SettingsFont.swift); no layout change yet.
2. Panel glass frame and glass header buttons with fallbacks (PanelController, AllotPanel, HeaderView).
3. Cards, chips, banners, first-run card and Resources restyle (CardParts, JobListView, BodyCards, ResourcesCard, PanelView).
4. Settings sidebar (SettingsWindowController, SettingsWindowModel, SettingsPage).
5. Menus, alert, accessibility pass (StatusItemController, labels, Reduce Transparency, Increase Contrast, Reduce Motion) and checks on macOS 14 or 15 and on 26 and 27.
6. Docs.

### Keeping design and code in sync

Change a decision with the design wizard in change mode against `design/macos/`; it reruns the dependent stages and updates the tokens. Update `Tokens.swift` from `tokens.json` by hand; the paths are named alike.

## Change log

- 2026-12-23: M4.1 (Mehran's decisions): the Settings pages become native grouped `Form`s (they were hand-built sections, not `Form`s as this spec said); the undo toast is a rounded rectangle with a 12 pt radius on regular material, not a capsule; the sidebar is always visible; the window first opens at 720 x 520. From the build: a grouped `Form` stops growing at about 700 pt, so the Sizes tables scroll sideways when they do not fit, also in a wide window.
- 2026-12-22: M3.2 (Mehran's decisions): the sparkline is labelled "CPU, 24 s", since allotd keeps 24 samples taken once a second (the boards say "CPU, 2 min"); the legend reads Used, GPU share, Reserved and Kept free; banners lay their tint over the card fill, so their text stays readable on clear glass. From the build: above the default Text Size a drive's activity takes its own line under its bar, because beside the bar it pushed the card past the panel's edge, and the collapsed summary shrinks to fit.
- 2026-12-22: M3.1 (Mehran's decisions): Kill keeps its 167 / 120 ms morph into Kill?; last-known cards are muted with a frozen bar everywhere in this spec (two tables still said 55%); Finished and Ended by allotd cards mute the command with no strikethrough; the resize answers More, Keep and Pin take Remove's look; the list ends 6 pt above the docked Resources card instead of running under it, since borderless cards that touch read as one.
- 2026-12-22: M2.1 brings Motion, Depth, the header button component and Handoff in line with the M0.2 glass spike (Mehran's checks on macOS 27): clipped glass frame, instant open with a 200 ms fade-out, slide back on unpin, `glassEffect` header buttons (tinted when on) with the matched-geometry Pin morph, fallback buttons as 28 pt squares, More options as a button that opens an `NSMenu`, drag from the summary and mark, `NSButton.hasDestructiveAction`.
- 2026-12-21: S20 review fixes (D022): concentric radii (panel 22), no opacity on ended or last-known text, solid focus ring, meter legend swatches, process icon instead of initials, 24 pt hit areas, consistent sample data.
- 2026-12-21: created by the design wizard (D001-D021). Supersedes `design/settings/DESIGN.md` D8 (toolbar tabs) on macOS with a sidebar (D021). Repairs two failing light tokens of `plan/design handoff` (waiting amber, subtle text) and darkens running, danger and muted text one step for glass (S20 check).
