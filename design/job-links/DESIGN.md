# Allot job card links design spec

## Status

| Field | Value |
|---|---|
| State | locked (Mehran approved, 2026-12-23) |
| Decided on | 2026-12-23 |
| Skill version | 1.0.0 |
| Produced by | design-wizard, spec mode, on Claude Code with a Design canvas |
| Decision log | `design/job-links/_archive/decision-log.yaml` (9 records, 9 active) |
| Canvas | https://claude.ai/artifact/EZcZEWdgS4UG4vBgReRh9r (private to Mehran; sources in `design/job-links/screens/`) |
| Milestone | M0.1 of `plan/job-links/ROADMAP.md` |

Scope: the two links on each job card and the card's right-click menu, on all four panels: the Windows tray (`tray/`, Fluent 2), the macOS app (`apps/macos`, the redesign in `design/macos/DESIGN.md`), the GNOME extension (`apps/gnome`, GNOME HIG) and the KDE plasmoid (`apps/kde`, Breeze). Nothing else on the panels changes.

Precedence: Mehran's fixed decisions below, then this spec, then `design/macos/DESIGN.md` (macOS tokens, focus ring, voice) and `design/settings/DESIGN.md` (copy rules, platform adaptation), then the skill defaults. The hard floor is not waivable.

## Fixed by Mehran (2026-12-23, not reopened)

- Clicking the command line (`lease.label`) brings forward the app that hosts the job: the terminal, the Claude desktop app or the IDE. Never a tab or a chat.
- Clicking the project name in the session strip opens that folder.
- Both actions are also in a right-click menu on each job card.
- macOS brings the app forward only, with no Accessibility or Automation permission.
- When the host app has several windows, the one whose title contains the project folder's name wins, else the most recent one.
- It ships in 0.11.0.

How the app is found and raised is not part of this spec: the spikes M0.2 (Windows, macOS) and M0.3 (GNOME, KDE) prove the method per panel.

## Decisions

Generated from `design/job-links/_archive/decision-log.yaml`.

| Step | ID | Decision | Value | Reason | Door | Decided by | Date |
|---|---|---|---|---|---|---|---|
| S0 | D001 | Intake and context scan | `brief` | The coordinator's task and the kickoff notes in `plan/job-links/PROGRESS.md`. | two-way | user | 2026-12-23 |
| 1 | D002 | Hover and pressed look | `B.tint` | Each panel's own flat-button hover sits behind the link text; no new look on any platform. | two-way | user | 2026-12-23 |
| 2 | D003 | Focus ring | `B.ring-and-tint` | The ring plus the hover tint stays visible over macOS glass and with Breeze's light blue. | two-way | user | 2026-12-23 |
| 3 | D004 | When a link cannot work | `A.plain-text` | Nothing pretends to be clickable; the tooltip keeps today's full text. | two-way | user | 2026-12-23 |
| 4 | D005 | Tooltips | `A.text-then-action` | Keeps the full command and path the card shortens, and names the action. | two-way | user | 2026-12-23 |
| 5 | D006 | Right-click menu | `B.actions-and-copies` | The two actions, then Copy command and Copy folder path; unavailable items grey out. | two-way | user | 2026-12-23 |
| 6 | D007 | Keyboard and screen readers | `A.two-more-buttons` | Native buttons in the visual order; Enter or Space acts; the menu key opens the menu. | one-way | user | 2026-12-23 |
| 7 | D008 | When bringing forward fails | `A.note-on-card` | In place, no new surface; read out to screen readers. | two-way | user | 2026-12-23 |
| 8 | D009 | The panel after a click | `A.close-when-it-works` | Closes once the app is in front; stays open on failure so the note shows; Stay open and Pin win. | two-way | user | 2026-12-23 |

Unchosen options are in `_archive/unchosen-options.md`; every option has a board on the canvas.

## Link states

One rule set for all four panels. M2.1 puts it in each panel's testable core; M1.1 supplies the data.

| Card | Command line | Project name |
|---|---|---|
| Active job, holder's host chain alive | link: show the host app | link when the folder path is openable |
| Active job, chain dead or empty | plain text | link when the folder path is openable |
| Recent or finished row (no holder) | plain text | link when the folder path is openable |
| Folder path empty or clipped by `MAX_CWD_CHARS` | (as above) | plain text |

- A link is a button: pointer, focus, Enter, Space, tooltip action line, menu item enabled.
- Plain text (D004): no tint, arrow cursor, not in the Tab order, tooltip shows today's text only, the menu item is greyed out.
- The panel re-reads the state on every update. After a failure with "is no longer running", the command turns plain at once, before the next update.

## Look

Each panel draws the link with its own flat-button states (D002, D003). The link's hit area is the text box plus 4 px left and right and 2 px top and bottom (1 px in the strip), drawn with a negative margin so nothing moves.

| Token | Windows tray (Fluent 2) | macOS (redesign) | GNOME (dark shell, light variant from the extension's light sheet) | KDE (Breeze) |
|---|---|---|---|---|
| Hover fill | `SubtleFillColorSecondary` (light `rgba(0,0,0,.0373)`, canvas draws `.06`) | `rgba(0,0,0,.07)` light, `rgba(255,255,255,.10)` dark | `rgba(255,255,255,.10)` dark, `rgba(0,0,0,.07)` light (as `.allot-action-remove:hover`) | highlight color at 16% with a 1 px highlight frame inside |
| Pressed fill | `SubtleFillColorTertiary`, text `TextFillColorSecondary` | `rgba(0,0,0,.13)` light, `rgba(255,255,255,.16)` dark | `rgba(255,255,255,.17)` dark, `rgba(0,0,0,.12)` light | highlight color at 32% with the frame |
| Text on hover and focus | `TextFillColorPrimary` | `semantic.fg.default` | the card's full text color | `Kirigami.Theme.textColor` |
| Corner radius | 4 (`ControlCornerRadius`) | 6 | 6 | 3 |
| Focus ring | Fluent double ring: 2 px `FocusStrokeColorOuter`, 1 px `FocusStrokeColorInner`, plus the hover fill | system focus ring (solid accent, 2 pt, 2 pt gap, as `design/macos` Accessibility), plus the hover fill | 2 px accent at 85% (shell focus), plus the hover fill | 2 px `Kirigami.Theme.focusColor`, plus the hover fill |
| Cursor on a link | hand | pointing hand | pointing hand | `Qt.PointingHandCursor` |
| Warning glyph color (failure note) | `SystemFillColorCaution` (`#9d5d00` light) | `semantic.status.waiting` | `.allot-warning` (`#f8e45c` dark, `#9c6e03` light) | `Kirigami.Theme.neutralTextColor` |

- The project name keeps its muted strip color at rest and turns to full text color on hover and focus, so it passes 4.5:1 over the tint even on dark macOS glass.
- No underline, no glyph, no color change at rest (D002): a link looks like today's text until hovered or focused.
- Increase Contrast and Windows high contrast: hover and focus use the system's own high-contrast colors (`SystemColorHighlightColor` on Windows, `tokens.hc.json` on macOS, the extension's `high-contrast.css`, Breeze High Contrast). Checked in M4.1.
- Reduce Motion: hover and pressed change at once on every panel; no transition is added.

## Tooltips (D005)

Two lines: today's text, then the action on a muted second line. Plain text keeps today's single line.

| | Windows tray | macOS | GNOME | KDE |
|---|---|---|---|---|
| Command, line 1 | full command (`lease.label`), monospace | same | same | same |
| Command, line 2 | Show `<App>` | Show `<App>` | Show `<App>` | Show `<App>` |
| Project, line 1 | full folder path | same | same | same |
| Project, line 2 | Open in File Explorer | Open in Finder | Open folder | Open folder |

- `<App>` is the host app's display name from the panel's own source (M0.2 and M0.3 name it: for example the exe's file description on Windows, `NSRunningApplication.localizedName` on macOS, the `Shell.App` name on GNOME, the task's display name on KDE). Samples: Windows Terminal, Terminal, Ptyxis, Konsole, Claude, Code.
- When no display name is found: "Show app" (Windows, GNOME, KDE tooltips), "Show App" (macOS menu).
- GNOME and KDE say "Open folder" because the file manager is the user's default and may not be Files or Dolphin.
- The tray already shows the command and path as tooltips (`FlyoutShell.xaml:185`, `:236`), as does KDE (`JobRow.qml:93`); the second line is added to those.

## Right-click menu (D006)

Right-click (or Control-click on macOS) anywhere on a job card. Native menus: `MenuFlyout` on the tray, `NSMenu` on macOS, a shell `PopupMenu` on GNOME, a Plasma menu on KDE.

| Order | Windows tray (sentence case) | macOS, GNOME, KDE (title case) | Enabled when |
|---|---|---|---|
| 1 | Show `<App>` | Show `<App>` | the command is a link |
| 2 | Open in File Explorer | Open in Finder (macOS), Open Folder (GNOME, KDE) | the project name is a link |
| | separator | separator | |
| 3 | Copy command | Copy Command | always (the full `lease.label`) |
| 4 | Copy folder path | Copy Folder Path | the folder path is openable (a clipped path is not copied) |

- Unavailable items stay in place, greyed out, so the order never changes.
- Icons follow each platform: Segoe Fluent glyphs on the tray and icon names on KDE (`utilities-terminal`, `folder-open`, `edit-copy`), none on macOS (macOS 27 hides menu item images, `design/macos` D015) or on GNOME shell menus.
- Kill and Remove stay on the card only (option C was not chosen).
- Copy gives no visible confirmation beyond the menu closing; the clipboard holds plain text.

## Keyboard and screen readers (D007)

- The project name and the command are native buttons in the Tab order. Order inside a card: project name, command, then Kill (or Remove and the resize answers), top to bottom as today.
- Enter or Space acts (Space on macOS, as for any button). Shift+F10 and the menu key open the card menu from either link or from Kill; on macOS VoiceOver's VO+Shift+M and Control-click open it.
- Plain text is not a button and takes no Tab stop.
- Names: role button; name = the full command or the project folder name (it contains the visible text); description = the action. For the project name the description also gives the path.

| | Narrator | VoiceOver | Orca (GNOME and KDE) |
|---|---|---|---|
| Command | "cargo test --release -p allot-core, button, Show Windows Terminal" | "cargo test --release -p allot-core, button. Show Terminal." | "cargo test --release -p allot-core push button. Show Ptyxis" |
| Project | "allot, button, Open in File Explorer, C:\Users\…\allot" | "allot, button. Open in Finder, ~/Projects/allot." | "allot push button. Open folder, ~/Projects/allot" |

- The macOS panel keeps today's rule: keyboard focus inside the panel needs the system's keyboard navigation setting, as for Kill today.

## When it fails (D008)

The note replaces the card's detail line for 4 seconds, with a warning glyph, then the detail line comes back. Screen readers hear it once.

| Case | Note |
|---|---|
| The host app is no longer running | `<App>` is no longer running |
| The app runs but no window was found | `<App>` has no window to show |
| The folder no longer exists (follows D008 by the same rule, not asked separately) | The folder `<name>` no longer exists |
| The folder could not be opened for another reason | Couldn't open `<name>` |

- After "is no longer running" the command turns plain at once (Link states).
- A second click during the 4 seconds restarts the timer; a note on another card does not affect this one.
- Announce: Narrator through a UIA notification event; macOS through an `NSAccessibility` announcement; GNOME and KDE through the accessible description or a live label, whichever the M3.3 and M3.4 builds prove Orca reads. M4.1 checks all four.
- No system notification is posted (option B was not chosen).

## After a click (D009)

| Result | Panel |
|---|---|
| The app came forward, or the folder opened | closes, unless the panel is kept open: Stay open (and Pin) on the tray (`FlyoutBehavior.StayOpen`), macOS and GNOME (`popup.js` Stay open), `keepOpen` on KDE (`main.qml:93`) |
| It failed | stays open and shows the note |
| A menu item | the menu closes first, then the same rule |

- On Windows the flyout would lose focus anyway when the app comes forward; the rule makes the close explicit and keeps the flyout open on failure.

## Per-panel notes

### M3.1 Windows tray (`tray/`)

- Command: `Flyout/FlyoutShell.xaml:236`. Project: `FlyoutShell.xaml:185`. Wrap each `TextBlock` in a `Button` with a subtle style (transparent background, `SubtleFillColorSecondary` hover, `SubtleFillColorTertiary` pressed, `ControlCornerRadius`, padding 4,2) or a `HyperlinkButton` restyled to that; keep the `TextBlock` styles (`AllotCommandTextStyle`, `AllotDetailTextStyle`), trimming and strike-through.
- Keep today's tooltips and add the second line (a `ToolTip` with two `TextBlock`s, the second in `TextFillColorSecondaryBrush`).
- `ContextFlyout` with a `MenuFlyout` on the card's root `Border`; items as D006 with `IsEnabled` bound to the link states from `Allot.Tray.Core`.
- `AutomationProperties.Name` = full command or folder name; `AutomationProperties.HelpText` = the action (and path). `IsTabStop` false when plain.
- Open the folder as `LogFolder.cs:20` does. Show the hand cursor through `ProtectedCursor` on a small derived control, as WinUI 3 exposes no cursor property on `Button`.
- The failure note takes the detail line's place in the job row template; announce with `AutomationPeer.RaiseNotificationEvent`.
- After a click: hide the flyout on success unless Stay open is on (D009).

### M3.2 macOS (`apps/macos`)

- Command: `Allot/Sources/Views/JobListView.swift:385`. Project: `JobListView.swift:218`. Each becomes a `Button` with a plain style that draws the tint on hover (`onHover`) and press, radius 6, and keeps the text styles of `CardParts.swift` (mono command, muted strip).
- Pointing hand: push `NSCursor.pointingHand` on hover. The panel is non-activating; M3.2 checks the cursor shows while Allot is not the active app, and drops it if it cannot (the tint still shows).
- `.help(...)` with two lines for the tooltip; `.contextMenu` with D006's items (title case); `accessibilityLabel` = full command or folder name, `accessibilityHint` = the action.
- Open the folder with `NSWorkspace.shared.open(URL(fileURLWithPath:))`, as `ServiceSections.swift:128-148` does.
- The failure note sits in the detail line; announce with `NSAccessibility.post(element:notification: .announcementRequested, userInfo:)`.
- After a click: close the panel on success unless Stay open or Pin is on.

### M3.3 GNOME (`apps/gnome/allot@mehran.tech`)

- Command: `cards.js:332` (`this.#command`). Project: `cards.js:324` (`this.#project`). Each becomes an `St.Button` (or keeps its label inside one) with a style class `allot-link`: `:hover` and `:focus` fill as the table above, `:active` the pressed fill, radius 6, in `stylesheet-dark.css`, `stylesheet-light.css` and `high-contrast.css`. `can_focus` and `track_hover` only while it is a link.
- Tooltip: the extension's own hover label (`hover-label.js`) with the second line.
- Secondary click (and the menu key) opens a `PopupMenu` on the card with D006's items; `Clipboard.set_text` for the copies.
- `accessible_name` = full command or folder name; the action through the accessible description. M3.3 checks Orca reads it.
- Pointing hand: set it on hover if the supported Shell versions offer a way from an extension; M3.3 checks it and otherwise keeps the default arrow.
- Open the folder with `Gio.AppInfo.launch_default_for_uri`, as `popup.js:798-802`.
- After a click: close the menu on success unless Stay open is on; keep it open on failure.

### M3.4 KDE (`apps/kde/tech.mehran.allot`)

- Command: `contents/ui/JobRow.qml:173`. Project: `JobRow.qml:93`. Each becomes a flat `PlasmaComponents.ToolButton`-like control (or a `MouseArea` with a Kirigami highlight) with the Breeze hover frame and fill, radius 3, `cursorShape: Qt.PointingHandCursor`, `activeFocusOnTab` only while it is a link.
- Keep the existing `PlasmaComponents.ToolTip` (`JobRow.qml:93`) and add the second line; add one on the command.
- Context menu: `PlasmaExtras.Menu` (or `PlasmaComponents.Menu`) on right-click and the menu key, D006's items with icon names.
- `Accessible.role: Accessible.Button`, `Accessible.name` = full command or folder name, `Accessible.description` = the action.
- Open the folder with `Qt.openUrlExternally`, as `apps/kde/src/widget.js:341`.
- After a click: `expanded = false` on success unless `keepOpen` is on; keep it open on failure.

### M4.1 Accessibility, docs and the beta

- Check per panel: keyboard only (Tab order, Enter, Space, menu key), Narrator, VoiceOver, Orca on GNOME and on KDE, high contrast and Increase Contrast, Reduce Motion, the failure announcement.
- Docs: one short section: "Click a job's command to bring its app to the front, and the project name to open its folder. Right-click a job for both, and to copy the command or path." Plus the limits: the app, not the tab or chat; macOS brings the app forward, not a single window.

## Accessibility

- Contrast: the hover tint keeps text at its full color, so text contrast is that of the card (`design/macos` checked 63 pairs; Fluent, Adwaita and Breeze defaults pass for body text). The Breeze focus color `#3daee9` is 2.6:1 on white by itself; the hover fill under the ring (D003) is what keeps focus visible there. M4.1 ran the contrast script on the built colors: 103 of 110 pairs pass. The seven below are all platform colors or older than the links: the accent focus ring against the card (KDE light 2.0:1 and 1.8:1 in the strip, GNOME dark 2.7:1 and 2.1:1, macOS dark strip 2.5:1), where the hover fill backs the ring; the KDE light warning glyph (2.3:1), which stands beside its words; and the muted project name at rest in macOS dark (4.1:1 on an estimated panel tone).
- Not color alone: links are found by hover, focus, tooltip and the menu; the failure note has a glyph and words.
- Targets: links are text-sized (about 20 px tall); the right-click menu and keyboard reach the same actions, as WCAG 2.5.8 allows for inline targets.

## Handoff

Format `handoff.code-first`: the milestone sessions read this file and the per-panel notes. M1.1 needs from this spec: the host chain, an openable flag for the folder path, and a display name for the host app (or the panel finds it). M2.1 implements the Link states table.

## Change log

- 2026-12-23: created in M0.1 (D001-D009) from Mehran's picks on the canvas, and approved by Mehran.
- 2026-12-29: contrast results added in M4.1. On macOS, Increase Contrast adds a 1.5 pt edge to a hovered, focused or pressed link, as on the cards. On Windows, a pressed project name keeps the full text color instead of `TextFillColorSecondary`, since overriding it crashed the card (M3.1).
