# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- macOS: builds, tests and other jobs without GPU work start at warning memory pressure when they
  fit the RAM budget of normal pressure. Before, all memory in use counted as taken at warning, so
  nearly every job waited, although macOS warns before it starts to swap for lack of memory. GPU
  jobs and benchmarks still wait, keep their place in the queue, and say that memory pressure is
  the reason. At critical pressure nothing changes.
- `GET /snapshot` and the `system_snapshot` tool report the memory pressure level on macOS
  (`memory.pressure`).

### Fixed

- macOS: a pinned or learned size is no longer cut to almost no RAM when its job asks for a lease
  at warning memory pressure.

## [0.11.1] - 2026-12-29

### Added

- On Windows, `allot doctor` shows how many more jobs the session it runs in can nest (`job
  nesting`) and asks for a restart of the session when fewer than 16 are left. The lease check
  hook gives the same warning before a heavy command.

### Changed

- `windows.lease_peaks` does nothing any more: a lease's memory on Windows is its session's, as it
  was with the setting off. A `config.toml` with the key stays valid.

### Fixed

- With automatic leases on, the lease check hook waits for room as long as `hook.wait_secs` says.
  The plugin and `allot install` did not tell the hook its timeout, so it stopped after 5 s. The
  plugin now needs Allot 0.11.0 or newer: an older `allot` refuses the argument and skips the lease
  check with a warning. A hook entry an older `allot install` wrote to `settings.json` stays as it
  is, and `allot doctor` says how to change it.
- Windows: with `windows.lease_peaks` on, every lease put the session's `claude.exe` in one more
  nested job for good. The limit of 64 per session started over with each allotd restart, so a long
  session reached the most Windows nests, about 100, and CMake, Node and other programs in it could
  no longer start child processes ("AssignProcessToJobObject: (50) The request is not supported").
  Leases get no job now. Restart a session that is already affected.
- Windows: a Claude process that shares its session with another one could get a new nested job each
  time the two took turns. It keeps its first one now.

## [0.11.0] - 2026-12-29

### Added

- Automatic leases, off by default (`hook.automatic_leases`; Settings > Service > Automatic
  leases). The PreToolUse hook takes a `normal` lease for a heavy Bash or PowerShell command itself
  and Allot ends it with the command, so Claude no longer calls `acquire_lease` and
  `release_lease` for it. It covers foreground, background and subagent commands, one lease per
  command. With no room the hook waits `hook.wait_secs` (60, up to 120), then blocks the command
  and hands the queued request to Claude, which waits with `acquire_lease` and only its
  `lease_id`, runs the same command again, and does not release it. Benchmarks, custom sizes,
  presets, pins and scripts the rules do not recognize still need a lease Claude asks for. allotd
  ends the lease from what the hooks report (the command ended, went to the background or never
  started; a turn is over) and from the command's process, and after 30 minutes with no command
  at all. New hook events: PostToolBatch, PermissionDenied, Stop and SubagentStop in the plugin
  and `allot install`, and Interrupt through `allot install` on Claude Code 2.1.335 and newer.
  `allot hook pre-tool --timeout <secs>` tells the hook how long it may wait. The Settings
  window has a switch and a wait, `allot doctor` checks the wait and the end signals,
  `allot leases` marks `[auto]`, and all four panels show an Auto chip. An older allotd does not
  start on a `config.toml` with the keys: turn the setting off before going back (runbook,
  Going back to an older version).
- The MCP server tells Claude when automatic leases are on (its instructions), and the rule, the
  skill and the tool descriptions explain what to do then: run recognized heavy commands, ask for a
  lease for the rest, and after a hand-over wait with only the `lease_id`, run the command again
  and not release it. With the setting off or an Allot without the feature they change nothing.

- RAM minimums: `min_ram_mb` in `acquire_lease`, `can_fit` and their HTTP requests, and per class
  and preset in `config.toml` or in Settings > Sizes ("Minimum memory"). A normal lease with one
  that does not find all its RAM free starts on the free RAM instead of waiting, rounded down to
  256 MB but never below the minimum. The reasons say "granted 2.0 of 4.0 GB RAM" and `allot
  status` "2.0 of 4.0 GB". There is no default, so without one RAM fits whole as before. A run
  that started short of RAM stays out of the job's history; `allot history` marks it "(short of
  RAM)".
- A lease short of RAM grows back: when the most it held over a window is above its reservation,
  allotd raises it to that peak plus `resize.ram_margin_pct` (25%), never past what it asked for
  and only into room free now. `resize.ram_enabled` (on) turns this off; both keys are on the
  Admission page of Settings. allotd does not lower a running lease's RAM by itself.
- Resize answers and pins cover RAM: More can grow it, Keep restores it and Pin stores it, and a
  pinned job's later leases reserve the pinned RAM. `ram_mb` in the `answer_resize` tool, the
  answer route and `[[resize.pins]]`, and `--ram-mb` on `allot answer` and `allot pins set`.
- The Windows tray app, the macOS menu bar app, the GNOME extension and the KDE widget show a
  lease short of RAM ("2 of 4 GB"), name RAM in resize lines and on More, Keep and Pin, and edit
  a pin's RAM in Settings > Admission. GNOME's cards now show their detail on hover.
- Beta releases, for those who turn them on: "Include beta releases" in Settings > Service >
  Updates of all four panels (`update.beta`, off by default) offers published pre-releases too,
  and `allot update --beta` counts them for one run. The check then asks GitHub's API for the list
  of releases instead of `releases/latest`. Turning it off keeps an installed beta until a newer
  stable release is out.
- `windows.lease_peaks` (off by default) measures each lease's memory in a job of its own, which
  RAM growth then reads in place of the whole session's.
- Links on the job cards of all four panels: a running job's command brings the app that runs it
  to the front, and the project name opens its folder. A right-click menu on the card has both,
  plus Copy Command and Copy Folder Path, and all of it works from the keyboard and with screen
  readers. When the app has ended or has no window, or the folder is gone, the card says so for a
  few seconds. The links bring the app forward, not the exact terminal tab or chat, and macOS
  brings the app forward as a whole. They need this version's allotd: with an older one the texts
  stay plain.

### Changed

- The macOS app, the DMG and the binaries in the macOS tarball are signed with an Apple Developer
  ID and notarized by Apple, so macOS no longer sends you to Privacy & Security to open Allot.
  Installed versions update to this one as usual. From then on the app only installs updates
  signed by the same Apple developer team.
- Update in a panel installs the version it offered, even when a newer release came out since.
- The `resource-guard` skill has Claude name `min_ram_mb` only when `can_fit` says a build, test
  run or other command it can narrow would wait for RAM, at about half the RAM requested. When
  the grant is short it narrows the command and says so in one line, and a command it cannot
  narrow waits for all its RAM. Builds and tests may therefore start with fewer parallel jobs
  where they queued before.
- The database gains three migrations for RAM sizes and each lease's memory peak. Going back to
  0.10.0 was not tried; reset the database if its allotd refuses it (see the runbook).
- The hooks also check the commands in a `$(...)` inside double quotes, and in bash backticks
  there, since the shell runs them: `echo "$(cargo test)"` now needs a lease.
- The macOS menu bar app has a new look. On macOS 26 and newer the panel and its three header
  buttons are Liquid Glass; macOS 14 and 15 get a standard material panel with square buttons. The
  panel opens at once and fades out when it closes.
- Its job cards, banners, first-run card and Resources are restyled: new state colors, a terminal
  symbol in place of initials for a job with no app icon, ended jobs muted rather than faded, an
  update banner in the accent color, meters with a fuller legend ("GPU share", "Kept free"), and
  the CPU graph in the Resources header as "CPU, 24 s".
- macOS Settings is one window with a sidebar of its pages instead of toolbar tabs. It can be
  resized, remembers its size and place, and keeps a number you typed when you switch pages.
- Stop Service, Delete Preset, Use Built-in Rules and Reset All Service Settings now ask with a
  red button, which Return still answers.
- Accessibility in the macOS app: Settings text and errors have more contrast, Increase Contrast
  adds solid edges, small buttons have larger click areas, focus rings are drawn whole, and
  VoiceOver names more controls and reads what each meter has used, reserved and kept free.

### Fixed

- At Text size Larger, the macOS Resources card no longer runs past the panel's edge while drive
  activity shows.
- With every meter off, the macOS panel now points to Settings > Panel instead of a More options
  menu that no longer has the meters.
- A number box in macOS Settings that has the keyboard no longer saves the old number again when
  you leave it after a reset.
- The Windows tray app, the GNOME extension and the KDE widget keep offering an update to or from
  a pre-release while a check runs.
- Leaving a number box in Settings that shows a rounded value no longer saves the rounded
  number. On GNOME and KDE 5533 MB shown in GB became 5120 MB and 100 s shown in minutes 120 s,
  and their boxes now show two decimals there; in the Windows tray app 5533 MB became 5530 MB.
- A pinned job's number box in Settings on macOS, GNOME and KDE no longer puts the old number
  back after an edit is saved.
- `GET /leases` and `list_leases` no longer pair a lease's new resize with its size from before
  it.
- The hooks no longer block a Bash command because the text of a heredoc mentions heavy work, as
  in `cat > note.md <<'EOF'`. A body is still checked when a shell in its pipeline may run it,
  and so are the `$(...)` and backticks in a body whose delimiter is not quoted.
- The hooks no longer block a command because of a stray quote in its text: a double quote in
  `git commit -m "$(cat <<'EOF' ...)"`, or an apostrophe in a PowerShell here-string.
- allotd no longer ends a lease as forgotten while its command runs in a shell that Claude Code
  started before the call, when that command does its work outside the session's process tree,
  such as in WSL.
- allotd now finds the process of a command that runs in a shell Claude Code started before the
  call, once that shell starts a program, so such a lease can be resized and its command stopped
  with Kill. It no longer takes a shell that only waits, such as the next call's, as a
  command's process, which could make Kill stop the wrong command. Where it cannot tell which of
  two sessions' leases a shell belongs to, it binds neither. A command that starts no program,
  made only of shell built-ins or PowerShell cmdlets, has no process to bind. The PostToolUse
  hook now tells allotd when a call has ended.
- The KDE widget loads on Qt 6.10, where Plasma showed an error in its place.
- The KDE widget shows commands and session IDs in the fixed-width font; Plasma gave it the
  normal one.
- On GNOME 50, Pin, Stay open and More options answer a click while the panel is pinned, Enter and
  Space on the panel button open the panel, and Orca no longer reads out a job's time each time it
  changes.

## [0.10.0] - 2026-12-11

### Added

- The KDE widget's metadata names its bug tracker (`BugReportUrl`).
- A Claude Code plugin, `allot@allot`, from this repository's marketplace
  (`claude plugin install allot@allot --marketplace meh7an/allot`). It carries the skill, the
  hooks, the MCP server and the rule, and runs the binaries in `~/.allot/bin` through its `bin`
  option; it carries no binaries of its own.
- `allot hook session-start`, the plugin's SessionStart hook, which prints the rule into the
  session.
- An official MCP Registry listing, `io.github.Meh7an/allot`, published by `distribute.yml` on
  each release. It points to the install guide, since the server needs the full install.

### Changed

- `allot install` sets up Claude Code through the plugin: it installs or updates `allot@allot`
  with `bin` set to its bin folder, and removes the hooks, the user-scope MCP server, the skill
  copy and the CLAUDE.md import it wrote before. Where `claude plugin` is missing or fails, it
  writes that setup as before. `allot update` keeps whichever is in place, and
  `allot uninstall` uninstalls the plugin. The MCP tools are now named
  `mcp__plugin_allot_allot__*`, so permission rules on `mcp__allot__*` need the new name.

- A custom profile without `min_cores` gets the default minimum, half its cores and at least
  1, like a class or preset. Before, its minimum was all its cores, so a custom lease was never
  lowered however little it used. It may now also start on fewer cores when the machine is
  busy; set `min_cores` to its cores to keep the old behavior.

### Fixed

- On Linux, `allot update` brings the KDE widget and GNOME extension Allot installed up to the
  installed version even when allot itself is current, so a panel that re-running `install.sh`
  left behind no longer stays old. `allot install` names such a panel and points at
  `allot update`; copies a store installed are still left to their store.

## [0.9.2] - 2026-12-10

### Fixed

- The GNOME extension's preferences window opens again; since 0.9.0 it showed "Extension Error",
  because a string in `prefs/tables.js` held a raw line break. A test now parses every script
  the extension ships.
- The GNOME extension drops a stop confirmation the shell would not open, and each panel menu
  class destroys its own menu.
- On GNOME 51 the GNOME extension's More options menu closes at once with the panel again;
  GNOME 51 takes options instead of an animation value there and faded it out.

## [0.9.1] - 2026-12-10

### Changed

- The GNOME extension starts and restarts allotd's systemd user unit through systemd's D-Bus
  API instead of running `systemctl`, so it spawns no process at all.
- The GNOME extension's code follows extensions.gnome.org's review practices: each widget class
  cleans up what it creates in its own `destroy()`, the preferences-only modules are in `prefs/`,
  optional calls and checks on methods that always exist are gone, the shell logs only failures,
  and comments say why rather than what. The KDE widget shares the same logic modules.

## [0.9.0] - 2026-12-09

### Added

- Resizing a running lease: allotd checks each normal lease `resize.delay_secs` (300) after its
  grant, then every `resize.interval_secs` (120), over the last `resize.window_secs` (120) of its
  session's 10-second averages. A run that stays `resize.gap_pct` (30%) or more below its
  reserved cores for the whole window is lowered to its mean plus `resize.margin_pct` (25%),
  rounded up to half a core and never below its minimum, and queued leases can start in the room
  at once. A shrunk or lowered lease whose run then uses more than it holds grows back the same
  way, never past the cores it asked for and never into room the queue head waits for.
  Benchmarks, leases whose minimum is all their cores, and samples that may miss load are never
  resized. `resize.enabled = false` turns it off; the keys are on the Admission page of Settings.
- The session hears each resize once through its hooks ("Allot lowered lease 42 (`cargo test`)
  from 8.0 to 3.5 cores: it used about 2.6 cores for the last 2 min. ..."), and the Windows tray
  app, the macOS menu bar app, the GNOME extension and the KDE widget show it on the running
  job's card.
- Answers to a resize: More grows the lease now as far as free room allows, Keep goes back to its
  size before allotd's resize, and both stop resizing for the rest of the run; Pin stores the
  job's size, so its later runs reserve it and are never lowered. From the card's buttons,
  `allot answer ID more|keep|pin [--cores N]`, the `answer_resize` MCP tool, and
  `POST /leases/{id}/answer` (GNOME: the D-Bus method `Answer`).
- Pinned jobs: `[[resize.pins]]` in `config.toml` (`job`, the fingerprint `allot history` prints,
  and `cores`). `allot pins` lists them, `allot pins set` and `allot pins remove` change them, and
  Settings > Admission > Pinned jobs edits and removes them.
- `Lease.resizes` (when, from and to cores, cause, measured cores) and `Lease.resize_hold`, a
  `resized` notice kind with `SessionNotice.resize`, and the answer route's request and response,
  with their schemas in `contract/`.
- The `resource-guard` skill says what a resize notice means: leave it unanswered as a rule,
  answer More or Keep only when Claude knows the run's next phase, and pin only when the user
  asks.

### Changed

- Use below a reservation now gives room back once allotd lowers the lease, where before the
  reservation stayed held until the lease ended.
- Setting control and value kinds are open, so a panel skips a kind it does not know (such as
  the pin list in an older panel) instead of failing on the Settings page.
- The database gains two migrations: resize records (`lease_resizes`, `notices.resize_id`) and
  the hold an answer puts on a running lease (`leases.resize_hold`). Going back to 0.8.0 was not
  tried; reset the database if its allotd refuses it (see the runbook).

## [0.8.0] - 2026-12-05

### Added

- `allot guard --lease ID -- CMD` runs a command only while lease `ID` of the calling Claude
  session is active, and makes it part of that lease: the lease stays while it runs, its whole
  tree counts in the session, and Kill ends it. It exits 125 without running the command when
  the lease is not active, belongs to another session, or allotd is down, so a script that
  launches jobs itself stops launching once its lease ends. The hook never blocks a command run
  through it.
- Work with no lease: a session that keeps its 10-second average at or above
  `leases.unleased_cores` (2.0) for `leases.unleased_secs` (60 s) with no active lease is told
  once through its hooks, with the cores and the busiest process. `leases.unleased_secs = 0`
  turns it off; both keys are on the Leases page of Settings. `allot status` lists the last
  hour's cases under "work with no lease".
- A UserPromptSubmit hook, `allot hook prompt`, delivers Allot's notices with the session's next
  turn, also the turn a finished background command starts, so a session that runs no shell
  call still hears that its job was stopped. `allot install` adds it.
- The Windows tray app, the macOS menu bar app, the GNOME extension and the KDE widget show a
  No lease line with the sessions that are busy with no lease, a warning mark on a running job
  whose measurement may miss load, and an optional "Work with no lease" notification (Panel
  page, off by default).
- `windows.strict_jobs` (on by default, Settings > Service): each Claude Code process runs in a
  job object its processes cannot leave, so what a command moves out of its process tree still
  counts in its session and Kill reaches it. Turn it off if a program fails to start with
  "access denied" inside a session.
- Measurement gaps: each session in `GET /snapshot` and `GET /ui/state` lists `gaps` while a
  bound command runs and allotd knows it may miss load (`no_holder_job`, `left_job`,
  `launcher`, such as `wsl` or `docker`).
- `POST /leases/{id}/guard`, `GET /session-notices`, `POST /session-notices/{id}/delivered`,
  `session_notices` and each session's `unleased` and `gaps` in `GET /ui/state`, with their
  schemas in `contract/`.
- The `resource-guard` skill covers one lease per launch, `allot guard` for scripts, checking
  that a stopped background task really ended, and what the no-lease notice means.

### Changed

- While a session holds an active lease, the hook binds every Bash and PowerShell call to it,
  not only the commands the rules call heavy, and a lease keeps one binding per call. A light
  call waits on allotd at most about 150 ms and runs unbound when allotd is slower or down. On
  Linux with `linux.scopes` on, each bound call's shell moves into the lease's scope.
- `Lease.binding` became `Lease.bindings`, a list, oldest call first; a binding made by
  `allot guard` has `guard: true`.
- Kill ends every process tree bound to the lease, and on Windows also what its commands moved
  out of their trees, such as the script Git Bash cuts from the tree in `bash script.sh`. A
  protected root spares only its own tree.
- A session's load includes what its commands moved out of their process tree: on Windows
  through its strict job, on Linux and macOS through the Unix session ID of each call's shell,
  and on Linux also through the lease's scope. Restart Claude Code sessions that were running
  during the update, so allotd tracks them with a strict job.
- Notices are stored with their own ID and kind (`killed`, `removed`, `unleased_load`). The
  `notices` list and `/notices` routes stay for older panels and show only kills and removals.
  Notice kinds and gap causes are open: a panel skips a kind it does not know instead of
  failing on it.
- The database gains three migrations that move lease bindings and notices into tables of their
  own and drop the old `leases` columns, so an older allotd cannot use it. Going back to 0.7.0,
  even with `--allow-downgrade`, needs the database reset (see the runbook).

### Fixed

- A lease no longer ends after 3 minutes while a command the rules do not call heavy, such as
  `bash script.sh`, still runs under it, and Kill stops such a command instead of refusing a
  lease with no binding.
- Windows: the load of a script that Git Bash cut from the process tree, and of `start` or
  `Start-Process` launches, counts in its session instead of as background, so its lease, its
  job history and admission see it.

## [0.7.0] - 2026-12-04

### Added

- `allot update` installs the latest release: it downloads the archive (on Windows the setup),
  checks it against its `.sha256`, installs it over `~/.allot/bin`, and restarts allotd with its
  leases kept. `allot update --check` only says whether a newer release exists (`--json` prints
  the `update` object of `allot status --json`), and `--version X.Y.Z` installs that release. On a
  Mac with Allot.app, the app takes the update; on Linux, a GNOME extension or KDE widget that
  Allot installed is replaced too, and loads at your next login (one from a store is left to the
  store).
- allotd asks github.com once a day whether a newer release exists: one `GET` of
  `https://github.com/meh7an/allot/releases/latest`, with no cookies and nothing that names your
  machine. `[update] check = false`, or Settings > Service > Updates, turns it off; nothing
  installs by itself either way. `allot status` and `allot doctor` say when a release is out.
- The Windows tray app, the macOS menu bar app, the GNOME extension and the KDE widget show an
  update banner and a card in Settings, with Update and Check Now, and raise one notification per
  release. Update available on the Panel page turns the notification off.
- The macOS app updates itself from GitHub releases: it checks the download, replaces its own
  bundle, asks macOS for an administrator only when the first try is refused, and clears
  quarantine. When macOS refuses all of that, the banner shows the new app in Finder with the
  release page and, when App Management refused, a button for Privacy & Security.
- `allot install --keep-setup` sets up only what the install already had: the Claude Code
  integration, and starting allotd at login. The macOS app uses it when it installs the service,
  so an update there does not add what you left out.
- `allot install --allow-downgrade`, or `ALLOT_ALLOW_DOWNGRADE=1`, installs an older release over a
  newer one. `allot update --version X.Y.Z --allow-downgrade` does the same.
- `allot update` and `allot doctor` say when an older Homebrew, cargo or npm copy of allot comes
  first on your PATH, with the command that updates that copy.
- `ALLOT_UPDATE_BASE` points the update check and download at another release folder: https, or
  http on a loopback address. It is for testing.
- `POST /update/check`, `POST /update/start` and `POST /update/announced` on allotd, the matching
  `CheckUpdate`, `StartUpdate` and `UpdateAnnounced` methods on D-Bus, and the `update` object of
  `GET /ui/state`, with their schemas in `contract/`.
- `allot-updater`, a new crate that finds, downloads and checks releases. It is internal to
  Allot and has no stable API.
- macOS: `allot-<version>.dmg`, a window to drag Allot onto Applications. Allot.app now carries
  `allot`, `allotd` and `allot-mcp`. The first run of a new app version installs them with its
  own `allot install` when `~/.allot/bin` holds older ones or none, which restarts allotd
  through its LaunchAgent and sets up Claude Code, and a notification says so. A later run that
  finds an older allotd offers Update Service in the panel and in Settings. The app never
  replaces a newer allotd.

### Changed

- `allot install` refuses to replace a newer allot in `~/.allot/bin`, since a `config.toml` saved
  by the newer one can hold settings the older one rejects. `--allow-downgrade` overrides it.
- The Homebrew cask is marked `auto_updates true`, because the app now updates itself, so a plain
  `brew upgrade` skips it. Run `brew upgrade --cask allot-app` once to get the app that does.
- Windows: the logon task starts allotd at normal priority. Task Scheduler's default is below
  normal, where allotd got no CPU time while other work kept every core busy and stopped
  answering. A task from an earlier install is registered again at normal priority.
- `allot install` on macOS clears the quarantine flag of the binaries it copies, so Gatekeeper
  does not stop a copy that came from a downloaded DMG or archive.

### Fixed

- Windows: an install or upgrade that fails after it quit the tray app starts the installed tray
  app again, instead of leaving no icon until the next sign-in.
- Windows: a tray app file that an install cannot replace keeps its name, instead of staying
  renamed aside and missing from the tray app.
- Settings in every panel say plainly when the service running is older than the panel and has
  no settings routes, with Restart Service and Open Logs, instead of reporting an answer
  Settings can't use. Reasons from allotd start with a capital letter in every banner.
- A lease no longer expires as "holder process exited" when its holder started after the sample
  allotd checks it against, which is up to a second old. A script that started its holder and
  asked for a lease at once, or right after allotd restarted, could lose it. A holder that exits
  right after it asks is now noticed up to a second later.

## [0.6.0] - 2026-11-21

### Added

- A Settings window in every panel (the Windows tray app, the macOS menu bar app, the GNOME
  extension and the KDE widget) that edits every key of `config.toml` and the panel's own
  settings. Pages: Panel, Admission, Sizes, Commands, Benchmarks, Leases and Service. Single
  values save as you change them; classes, presets and rules are edited in a dialog and saved
  whole. allotd writes the file: it validates the change first, keeps your comments and layout,
  writes atomically and reloads. A hand edit made meanwhile is caught and shown, and an invalid
  file or a stopped service makes the pages read-only.
- What fits on this machine: Admission and Sizes show how many jobs of each class fit now and
  with every lease ended, at full size and shrunk, for the values on screen before they are
  saved.
- Test a command: Commands shows which rule and class each command of a line gets, with the
  rules being edited, and marks the matching rule.
- `GET` and `PATCH /settings`, `POST /settings/preview` and `POST /classify` on allotd, with
  their schemas in `contract/`.
- `POST /shutdown` takes an optional body, `{ "by": "cli" }` or `{ "by": "panel" }`. With it,
  allotd writes the stop record before it stops (`contract/shutdown-request.schema.json`).
- Screen readers hear errors, banners, the outcome of a save and the result of Test a command
  without a focus change, and read each class or preset row as one sentence.

### Changed

- Stopping the service keeps it stopped. `allot daemon stop` and Stop service in a panel write
  `~/.allot/stopped.json`; until `allot daemon start`, Start service in a panel, or the next
  sign-in, sessions do not start allotd, and the hook lets heavy commands through without a
  lease. `allot status` and `allot doctor` show the stopped state.
- The panels' More options menus shrink to Settings, Stop or Start service and Open logs (and
  Quit on macOS); meters and notifications moved into Settings.
- The GNOME extension talks to allotd over the session bus (`tech.mehran.Allot`) instead of
  loopback HTTP, as extensions.gnome.org review asked. It follows leases at once through a
  `JobsChanged` signal and needs the allotd of the same release.
- On Windows the flyout opens next to the tray icon and slides from whichever edge the taskbar
  is on: bottom, top, left or right. The tray icon's menu opens away from the taskbar.
- allotd refuses a request whose `Host` is not `127.0.0.1` or `localhost` on its port, `/health`
  included, so a web page cannot reach it through DNS rebinding. Lease labels and command lines
  are cut to 512 characters. A config error on `/health` names `config.toml` without its folder.
- A session's agent no longer runs `allot kill`, `allot remove` or `allot daemon stop` on its
  own: the hook asks you first.
- Kill spares a Claude Code session inside the killed tree, such as a `claude -p` the command
  started, whether or not it holds a lease, on every OS and with or without a Linux scope.
- `leases.heartbeat_ttl_secs` must be at least 10, and a class or preset's `cores` at most
  4096; a `config.toml` outside these is rejected with the key named.
- allotd re-reads its token file when a request brings another token, so a token file replaced
  while it runs takes effect without a restart, and the panels' Restart service works again.
- The GNOME extension starts allotd only through its systemd user unit, and says to run
  `allot install` when the unit is missing. When allotd runs without the session bus, the
  extension says so and offers a restart instead of showing it stopped, and it never starts a
  second one. Opening Settings leaves window handling to GNOME.
- The GNOME and KDE Settings windows share one wording: Open File and Show in Folder in Files,
  one accessible description per row, and a note when `config.toml` does not exist yet.
- A settings request whose body is not the JSON the route takes gets a `SettingsRefusal` over
  HTTP and D-Bus, as every other settings refusal does.
- The GNOME extension's Settings window no longer names a port; it says when allotd is not on
  the session bus. The extension ships with its license and without the HTTP client, which
  only the KDE widget uses.

### Fixed

- allotd shuts down gracefully when it is stopped right after it starts. A stop signal
  sent once its port answered, but before its handlers were in place, ended it at once.
- On Windows a Kill no longer ends processes that another program started after it was given
  the PID of a process the kill had already ended.
- A lease no longer binds to another lease's command, or to a command its session started
  after the lease's own command ended, so Kill and idle release act on the right processes.
- Lowering Lease timeout in Settings no longer expires the leases of sessions already open:
  allot-mcp sends each heartbeat by the expiry allotd last gave, not by the startup config.
- A mistake in `config.toml` no longer locks clients out of a running allotd. allot-mcp,
  `allot daemon stop`, `allot status` and `allot doctor` use the file's port, or the default
  one, and print a warning.
- A start of allotd that fails, such as on a taken port or an invalid config, keeps the user's
  stop on record.
- `allot install` keeps the file mode of Claude Code's files and never overwrites a change
  Claude Code saved while it ran.
- A Kill or Stop sent over D-Bus while allotd shuts down finishes first, and a slow session bus
  no longer holds up the HTTP API at start.
- Settings in every panel: a save refused for any reason but a file in use waits for Try again
  instead of retrying every 600 ms, and one refused because allotd did not answer is sent again
  once it answers. A refresh can no longer bring back an old revision and report a change
  outside Settings. A refusal no setting owns is shown before the edits are undone. A blank or
  duplicate entry no longer counts as an unsaved change. Values round half away from zero in
  every panel, so 256 MB reads 0.3 GB everywhere.
- Settings on Windows and macOS show why Start service or Stop service failed and name the port
  the panel dials, and Quit saves changes not sent yet. A Cores value too large for a number
  is refused instead of crashing the macOS app.
- On Windows, banners no longer take keyboard focus every few seconds, the Headroom slider stops
  below 100, and values shown in larger units keep their decimals.
- On macOS, the Settings window keeps its place when left at the top of the screen, and a
  cancelled Stop service no longer reads as stopped.
- The GNOME extension and the KDE widget keep polling after an error while showing an update,
  and GNOME's Stop service shows a short reason instead of the D-Bus error.
- KDE's Open logs works when the home folder's path holds `#` or `%`.

## [0.5.0] - 2026-11-17

### Added

- Run statistics: the median, p90 and max of cores, RAM, GPU, VRAM and run time over a job's
  newest 20 clean runs. `allot history` shows them as a table per job and above a job's runs,
  and they are in `/history` and `/history/runs` (`stats`). `release_lease` says what the run
  used (`run`) and what the next run of the command would reserve (`next`).
- The panels on Windows, macOS, GNOME and KDE show "5.6 of 8 cores" on a running lease that
  started with fewer cores, and a median and max line under a recently finished job with 2 or
  more runs.
- `[estimates]` in `config.toml`: `lower` (true), `min_runs` (3) and `margin_pct` (10).
- The runbook's Admission section explains the room, minimum cores, learned estimates, live
  overruns and how to read a queued lease's reasons. Its Configuration table now lists every
  key, `min_cores` and `[presets.*]` included.

### Changed

- Learned estimates lower as well as raise. After 3 clean runs of the same command in the same
  directory, a lease reserves what they used plus 10% (p90 of cores, GPU and VRAM; the highest
  peak of RAM) instead of its declared profile, never below 0.25 cores, 256 MB or a `min_cores`
  the request names. Run time never lowers, benchmarks never lower, and lowering never makes a
  lease low impact. The reasons say what changed, for example "cores 2.2 from p90 of 3 past
  run(s) plus 10% (declared 8.0)". A job whose work runs outside its Claude session, such as
  tests in containers, no longer counts twice: once as its reservation and once as background.
- Admission counts each session that holds leases at the larger of its reservations and what
  it uses (its 10 s average cores and its RAM), so a job running hotter than it reserved holds
  back new grants, and background load is the machine's 10 s average less those sessions' own.
  For its first 15 s, a lease that history lowered counts at its declared cores. Queued reasons
  name the lease: "3.5 more in use by lease 1", "7.6 more held by lease 1 for its first 15 s".
- Leases carry `declared_cores` when history lowered their cores.

### Fixed

- Windows: a session's CPU load now counts processes that start and exit between two samples,
  and the last stretch of those that exit. allotd puts each session's `claude.exe` in a Job
  Object without limits and credits the job's CPU time that no sampled process accounts for to
  the session. A clean `cargo build --workspace` measured 74 to 77% of its CPU time in its
  session before and 100% after; the rest had counted as load from outside any lease.

## [0.4.0] - 2026-11-15

### Added

- One-line install: `install.sh` for Linux and macOS and `install.ps1` for Windows download the
  release package for the machine, check it against its `.sha256`, and run `allot install` (on
  Windows, the setup, silently). They take a version to pin and stop with a clear message on a
  platform without a package.
- `allot doctor` checks the binaries, `PATH`, the config, allotd and its version, and what
  `allot install` registers, and says what to fix. It changes nothing.
- `allot status --watch [--interval SECS]` redraws the status until Ctrl-C.
- `--json` on `status`, `leases`, `history`, `kill`, `remove`, `daemon status` and `doctor`. It
  prints allotd's own responses, with JSON Schemas in `contract/`.
- `allot completions <bash|zsh|fish|powershell|elvish>` and `allot man`. Release packages carry
  the scripts and `allot.1`, and `allot install` sets up bash and fish completions.
- Colour in `status`, `leases`, `history` and `doctor`, with `--color auto|always|never`. It
  follows `NO_COLOR` and `CLICOLOR_FORCE` and is off when piped.
- `--help` shows examples.
- The Windows setup puts `%USERPROFILE%\.allot\bin` on the user `PATH`, so `allot` runs in any
  new terminal, and its uninstaller takes it off again.
- npm: `npm install -g @meh7an/allot`, then `allot install`. npm installs only the binaries for
  the machine, with nothing downloaded or run at install time, and `allot` reminds you to run
  `allot install` until `~/.allot/bin` matches the package. `allot doctor` accepts npm's
  launcher on `PATH`.
- crates.io: `cargo install --locked allot-cli allotd allot-mcp`, or the same three names with
  `cargo binstall` for the release binaries, then `allot install`. A missing binary is reported
  with that line, and `allot doctor` accepts cargo's identical copy on `PATH`.
- A lease can start with fewer cores than it asked for. When not all of them are free, allotd
  grants the free cores down to a minimum instead of queueing the lease, and its reasons say,
  for example, "granted 5.6 of 8.0 cores". `acquire_lease` and `can_fit` take `min_cores`, and
  each class and preset in `config.toml` has its own `min_cores` (by default half its cores, at
  least 1). RAM, GPU and VRAM never shrink, and a benchmark always waits for its full request.
  Leases carry `asked_cores` and `min_cores`, `allot status` shows "5.6 of 8.0 cores",
  `allot classes` shows each minimum, and the `resource-guard` skill says when to set one.

### Changed

- Errors fit on one line, and a `hint:` line says what to run next when allotd is not running
  or a lease ID is wrong.
- A lease queued for cores says who holds them, for example "cores: 8.2 requested, 0.0 free
  (8.0 held by 1 lease, 5.6 in use outside leases)".

### Fixed

- On a Windows without the Visual C++ Redistributable, `allot.exe` could not start
  (VCRUNTIME140.dll was not found), so the setup installed nothing while reporting success. The
  Windows binaries now carry the C runtime themselves.
- On Windows, a session could have every lease expire the moment it was made ("holder process
  exited") while its Claude Code was running, and the hook then blocked its builds and tests.
  allotd read the session's start time as 0 when it could not open the process the first time it
  saw it, and never read it again. It now reads such start times again on every sample.
- `pnpm test:engines`, `pnpm build:css` and other `pnpm build*` and `pnpm test*` scripts are now
  heavy work, so the hook binds them to their lease. Before, such a lease could end as idle after
  180 s while its tests still ran.

## [0.3.0] - 2026-11-04

Allot now runs on Linux and macOS too, with a native panel on each, and is called Allot instead
of Resources Helper. Windows keeps its setup, tray app and behavior.

### Added

- Linux: x86_64 and aarch64 tarballs for glibc 2.35 and newer. `allot install` sets up a systemd
  user unit and the `allot` icon. Each lease's command runs in a cgroup v2 scope of its own where
  systemd allows it, which gives exact usage and an atomic kill, with optional CPU and memory
  limits; otherwise leases follow the process tree. GPU figures come from NVML, DRM fdinfo, and
  amdgpu sysfs.
- Linux panels, as separate packages: a GNOME Shell extension (48 to 51, tested on 50) and a KDE
  Plasma 6 widget (tested on 6.8), with the Windows flyout's job cards, Kill and Remove, Resources
  card, first run, and notifications.
- macOS on Apple Silicon, 14 or newer: a Homebrew tap, `meh7an/allot`, with a formula for the
  binaries and the `allot-app` cask for the menu bar app, also as release assets. `allot install`
  sets up the LaunchAgent `tech.mehran.allotd`. The app is signed ad hoc, so macOS asks once per
  version (see the README). GPU figures come from IOKit, and video memory counts against RAM.
- Keyboard use, screen readers, text scaling, and high contrast in the three new panels.
- `acquire_lease` tells a session when no lease ending would make room for its request, so it
  says so instead of waiting silently.
- The Windows tray says when Windows has Allot's toasts turned off, with a link to the setting.

### Changed

- On macOS, while memory pressure is normal, admission counts only wired memory as load, so a
  local model holding most of RAM no longer keeps every lease queued.
- `allot --version` prints `allot`, not the package name `allot-cli`.
- The Windows tray icon shows play, benchmark, and clock badges.
- Resources Helper is now called Allot, and everything it installs is renamed:

  | Before | Now |
  |--------|-----|
  | `rh.exe`, `rhd.exe`, `rh-mcp.exe`, `rh-tray.exe` | `allot.exe`, `allotd.exe`, `allot-mcp.exe`, `allot-tray.exe` |
  | `%USERPROFILE%\.resources-helper\` | `%USERPROFILE%\.allot\` |
  | `rh.db`, `rhd.lock`, `logs\rhd.log` | `allot.db`, `allotd.lock`, `logs\allotd.log` |
  | MCP server `resources-helper` | MCP server `allot` |
  | `~/.claude/resources-helper.md` | `~/.claude/allot.md` |
  | Logon task `resources-helper`, Run value `Resources Helper` | Logon task `allot`, Run value `Allot` |
  | `RH_*` environment variables | `ALLOT_*` |

  The setup, or `allot install`, takes over an existing Resources Helper install: it copies
  the database, token, config, tray settings, and logs into the new folder, replaces the logon
  task, the Run entry, the Start menu shortcut, the MCP server, the hooks, and the CLAUDE.md
  import, and removes the old binaries. allotd keeps the old port and token, so sessions that
  are open during the upgrade keep working until they restart. The rest of the old folder is
  deleted by a later install once nothing runs from it.

## [0.2.0] - 2026-10-25

Adds a tray app that shows every session's jobs and can stop them, and makes `allot install`
set up everything on its own.

### Added

- The Allot tray app (`allot-tray.exe`, WinUI 3, Native AOT): a notification-area icon that
  shows whether the machine is idle, busy, or has jobs waiting, and a flyout with every
  session's running and queued jobs, their process, command, class, time, and estimate.
- Kill and Remove in the flyout, both two-step. Kill ends only the process tree the lease's
  command started and refuses Claude Code itself, allotd, allot, allot-mcp, and anything older
  than the command. Remove takes a queued request out of the queue. The session is told either way and
  asks you whether to retry or skip.
- A benchmark card that follows a `benchmark_exclusive` lease through draining, waiting for
  quiet, and running alone, and reports background noise when it finishes.
- A Resources card with CPU, RAM, GPU, VRAM, and drive meters showing used, reserved, and free
  capacity, and a CPU history line.
- Toasts for a stopped service, a job running well past its estimate, finished jobs and
  benchmarks, and jobs stopped from outside the flyout, each with its own switch.
- A service-down banner with Start service, a first-run card, and Launch at logon.
- Keyboard and Narrator support, high contrast, and layouts that hold at 100-300% scaling and
  larger text.
- `allot kill` and `allot remove`, and end causes in `allot status` and `allot leases --all`.
- `allot hook post-tool`, a PostToolUse and PostToolUseFailure hook that tells the session when
  you stopped its job; PreToolUse and the MCP tool results report it too.
- Lease presets (`cpu_small`, `cpu_medium`, `gpu_small`, `quick`, `low_impact`, and your own
  under `[presets.<name>]`), so a job can reserve less than a whole class.
- Quick leases (an estimate of 15 s or less) and low-impact leases, which can run while a
  benchmark waits or runs; allotd ends a quick lease still active after 60 s.
- allotd ends a lease that was forgotten: no command runs under it any more and its session has
  been idle for 3 minutes.
- Fixed drives with free space and read and write rates, and executable paths, in the
  machine snapshot.

- `allot-<version>-setup.exe`, a per-user setup (no admin) that installs everything, sets up
  Claude Code and autostart, adds a Start menu entry, and uninstalls from Apps & features,
  optionally with your data.

### Changed

- `allot install` sets up everything itself, with nothing left to paste:
  - the tray app in `bin\tray\`, started, with Launch at logon on the first install
    (`--launch-at-logon on|off` to choose);
  - the MCP server, through `claude mcp add`, or in `~/.claude.json` when `claude` is not
    found;
  - the three hook entries in `~/.claude/settings.json`;
  - the rule, in `~/.claude/allot.md`, imported into `~/.claude/CLAUDE.md` in place of a copy
    pasted by hand;
  - the scheduled task that starts allotd at logon.

  Edited files are backed up beside them as `<name>.allot-backup`. `--no-claude` and
  `--no-logon-task` leave those parts out, and `--tray <dir>` installs a tray build from
  elsewhere.
- `allot uninstall` also quits and removes the tray app and its Launch at logon entry, and
  removes the MCP server, the hooks, the rule import, and the scheduled task.
- The release zip includes the tray app in a `tray` folder.
- A queued lease keeps waiting without asking you first; the session says in one line what is
  ahead and the estimated wait.

### Removed

- `claude-md-rule.md` in the data folder; the rule now lives in `~/.claude/allot.md`.

## [0.1.0] - 2026-10-23

First public release.

### Added

- `allotd`, a per-user daemon on `127.0.0.1` with bearer-token auth, a single-instance lock,
  and a SQLite ledger (Diesel, WAL, embedded migrations) of leases, their audit trail, and job
  history.
- A Windows sampler for CPU, RAM, GPU, and VRAM through PDH counters and DXGI, with per-process
  attribution, including short-lived build processes.
- Admission control with a configurable headroom, EASY backfill without starvation, heartbeat
  expiry, and reaping of leases whose session process has exited.
- `benchmark_exclusive` leases that drain the machine, wait for a quiet window (capped by
  `benchmark.max_quiet_wait_secs`), and record background noise on release.
- Learned job profiles: each released lease records what the job used, and later runs of the
  same command in the same folder are estimated from the p90 of that history.
- `allot-mcp`, an MCP server with `system_snapshot`, `can_fit`, `acquire_lease`,
  `release_lease`, and `list_leases`, which heartbeats its leases and releases them when the session ends.
- `allot hook pre-tool`, a PreToolUse hook for the Bash and PowerShell tools that denies heavy
  commands without a covering lease and fails open when allotd is down.
- A token-based heavy-command classifier with configurable rules, shown by `allot classes`.
- The `resource-guard` skill and a CLAUDE.md rule that tell sessions when and how to lease.
- The `allot` CLI: `status`, `leases`, `history`, `classes`, `daemon start|stop|status`,
  `install`, and `uninstall [--purge]`.
- Restart recovery of active and queued leases, log rotation, retention pruning, and config
  hot reload.
- A logon task for autostart, and a runbook for health checks, troubleshooting, and
  configuration.

[Unreleased]: https://github.com/meh7an/allot/compare/v0.11.1...HEAD
[0.11.1]: https://github.com/meh7an/allot/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/meh7an/allot/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/meh7an/allot/compare/v0.9.2...v0.10.0
[0.9.2]: https://github.com/meh7an/allot/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/meh7an/allot/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/meh7an/allot/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/meh7an/allot/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/meh7an/allot/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/meh7an/allot/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/meh7an/allot/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/meh7an/allot/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/meh7an/allot/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/meh7an/allot/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/meh7an/allot/releases/tag/v0.1.0
