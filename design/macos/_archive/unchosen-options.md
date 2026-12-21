# Unchosen options

Cards of options Mehran did not pick, with the reason each lost. Appended per stage.

## S2 Platform strategy (D003)

- **B: Microsoft's Fluent look on the Mac** (`platform.cross-brand-uniform`). The Windows flyout redrawn on the Mac: acrylic, 8 and 6 pt radii, square 32 pt buttons, Fluent accent. Lost: no Liquid Glass, foreign on Tahoe and Golden Gate, every control hand-drawn; it is the old look the redesign leaves. Canvas: `FluentOnMac.dc.html`.
- **C: Pure macOS 26** (`custom.apple-pure`). One grouped list, glass buttons, OS accent and system colors; Fluent tokens and job cards dropped. Lost: drops the Fluent base Mehran asked for, and the OS accent would carry state. Kept as the fallback if A fails a later check. Canvas: `ApplePure.dc.html`.
- **Minimum macOS 15 or 26.** 15 unlocks window APIs but drops Sonoma users; 26 removes fallbacks but drops 14 and 15 users and needs an updater minimum check. Lost to staying on 14. Canvas: `MinOS.dc.html`.

## S3 Accessibility (D004)

- **AA baseline** (`a11y.aa`): cheapest, but nothing covers macOS 27's clear-glass setting or Increase Contrast, which the app already supports. Lost to AA plus.
- **AAA** (`a11y.aaa`): 7:1 for all text, 12 pt minimum, 44 pt targets; cards grow about a third, so fewer jobs fit in the 640 pt panel. Lost to AA plus.

## S6 Navigation (D007)

- **MenuBarExtra(.window)** as in GrouPN: system window and dismissal, but Pin becomes a second "Allot Monitor" window and MenuBarExtraAccess is a new dependency. Canvas: `HostMenuBarExtra.dc.html`.
- **Detaching NSPopover**: system glass and arrow, drag off to float in place of Pin; the arrow breaks the Windows flyout's look. Kept as the flyout fallback. Canvas: `HostPopover.dc.html`.
- **Settings toolbar tabs** (approved D8 of design/settings): recommended, but Mehran chose the sidebar. Kept as the Settings fallback. Canvas: `SettingsTabs.dc.html`.

## S7 Flyout layout (D008, kept as D023)

- **One list per state**: hairline rows, session on the second line; denser (about 62 pt against 89 pt per job), most Apple-like; sessions less visible. Canvas: `LayoutStateList.dc.html`.
- **One card per session**: jobs as rows with state icons; state groups and counts leave the list, breaking parity with the other panels. Canvas: `LayoutSessionCards.dc.html`.

## S10 Color (D011)

- **Neutral ink** for Allot-drawn controls: never alarming, but heavier and less personal. Canvas: `AccentInk.dc.html`.
- **Fixed Allot blue** `#005fb8`: same as Windows, but ignores the user's accent. Canvas: `AccentFixed.dc.html`.

## S11 Type (D012)

- **Today's handoff sizes** 14/13/12: a point larger than other Mac apps, fixed sizes rather than roles. Canvas: `TypeHandoff.dc.html`.
- **Apple styles without Text Size**: most native, but removes a setting (parity). Canvas: `TypeSystemOnly.dc.html`.

## S13 Glass (D014, kept as D026)

- **Frame only** (recommended): glass never stacked; Mehran chose glass buttons too. Kept as the fallback if header legibility fails on clear glass. Canvas: `GlassFrame.dc.html`.
- **No glass**: best legibility, looks dated on Tahoe and Golden Gate. Canvas: `GlassNone.dc.html`.

## S14 Menu bar mark (D015)

- **Mark plus count**: readable numbers, but the item's width changes. Canvas: `MarkCount.dc.html`.
- **Bars show load**: busy and hard to read at 16 pt. Canvas: `MarkLoad.dc.html`.

## S15 Motion (D016)

- **Springy**: livelier, but animates actions used many times a day. Canvas: `MotionSpring.dc.html`.
- **Minimal**: jobs vanish without a transition. Canvas: `MotionMinimal.dc.html`.

## S16 Meters (D017, kept as D027)

- **Native Gauge**: least code, loses used-against-reserved and the sparkline. Canvas: `MetersGauge.dc.html`.
- **Stacked bars**: cleaner than hatching, but used and reserved blur when close, and it differs from the other panels. Canvas: `MetersStacked.dc.html`.
