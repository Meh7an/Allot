# Allot runbook

The sections without an OS in their name use Windows paths, relative to `%USERPROFILE%\.allot\`
unless they start with `~` or a drive, and `allot` means `bin\allot.exe`. On Linux and macOS the
same files are in `~/.allot`; the Linux and macOS sections cover what differs.

## Is it working?

| Check | Healthy result |
|-------|----------------|
| `allot daemon status` | `allotd <version> running at http://127.0.0.1:47823 (pid ..., up ... s)` |
| `allot status` | Machine usage and one block per session. A `config REJECTED` line means allotd kept its previous config (see below). |
| `allot doctor` | Every line `ok`. With `hook.automatic_leases` on it also shows `hook wait` (how long the hook can wait for room, and why it is cut short: a `settings.json` entry from an older Allot passes no `--timeout` and waits 5 s at most, which is not a warning; `allot install` does not rewrite it, and the line says how to) and `end signals` (PostToolBatch, PermissionDenied, Stop, SubagentStop and Interrupt as registered or missing; `allot install` adds a missing one). Interrupt is written to `~/.claude/settings.json` only when `claude --version` is 2.1.335 or newer, since older Claude Code versions open a dialog at start over an event they do not know, and is left out when the version cannot be read. |
| `allot leases` | One line per lease. A lease Allot's hook took for one command is marked `[auto]` before its command, and `--json` has an `automatic` object on it. |
| `claude mcp get allot` | `Connected`, command `...\.allot\bin\allot-mcp.exe` |
| `Get-ScheduledTask allot` | State `Ready` (allotd already started) or `Running` |
| `Get-ScheduledTaskInfo allot` | `LastTaskResult` 267009 (still running). 1 means allotd exited at once: usually another allotd was already running, which is not logged (it fails before logging starts, so two daemons never share the log); other startup errors are in `logs\allotd.log`. |
| `logs\allotd.log` | A startup line, then lease grants and releases |
| The tray icon | The Allot mark in the notification area (it may sit in the overflow); its tooltip summarizes the jobs. While allotd is down it shows the down icon, and the flyout a "Service stopped" banner with Start service. |
| `Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run -Name 'Allot'` | The quoted path of `bin\tray\allot-tray.exe`, while Launch at logon is on |
| `logs\tray.log` | A `started` line per launch, then the flyout and tray events |

`allotd.exe` is a windowless program: run from a terminal it prints nothing, not even
`--help`. Use `allot daemon status` for its version and `logs\allotd.log` for its errors.

## Who starts allotd

- The logon task `allot`, which the install registers, starts it when you log on.
- `allot-mcp` (on a tool call or a heartbeat) and `allot status` start it when it is down,
  using the `allotd.exe` beside their own executable.
- The hook never starts it, so a heavy command never waits on a daemon start.
- `allot daemon start` starts it by hand; `allot daemon stop` stops it gracefully and keeps it
  stopped: it writes `stopped.json` in the data folder, and while that file exists `allot-mcp`
  and `allot status` do not start allotd, and the hook lets heavy commands run without leases.
  Stop service in a panel (the tray app, the menu bar app, the GNOME extension, the KDE widget)
  does the same and records `"by": "panel"`. Any start of allotd removes the file:
  `allot daemon start`, Start service in a panel, or the logon task at your next logon.

The tray app itself starts at logon from the Run key value `Allot` (Launch at logon in its
tray menu, or Startup apps in Task Manager). `allot install` turns it on the first time it
installs the tray app and leaves it as you set it afterwards. Launching
`bin\tray\allot-tray.exe` while it runs opens the flyout; `allot-tray.exe --quit` asks the
running app to quit.

## Linux

Paths in this section start at your home folder, and the data folder is `~/.allot`.

The systemd user unit `allotd.service` does the logon task's job. `allot install` writes it to
`~/.config/systemd/user/`, enables it, and starts it; `allot uninstall` removes it, but only when
it starts this install's `allotd`.

```bash
systemctl --user status allotd
journalctl --user -u allotd
```

- `allot-mcp`, `allot status`, and `allot daemon start` start allotd through the unit when the
  unit runs the same file, and directly otherwise.
- The unit has no restart policy, like the logon task: the next client starts a crashed allotd.
- allotd stops at your last logout. `loginctl enable-linger` keeps it running after that.
- `allotd.log` is in `~/.allot/logs/`, the same as on Windows.

The GNOME extension, panel and Settings window alike, talks to allotd over the session bus
instead of HTTP, as extensions.gnome.org asks: allotd owns the name `tech.mehran.Allot` and serves
the interface `tech.mehran.Allot1` at `/tech/mehran/Allot`. The bus needs no token; allotd answers
only callers of its own user. The extension watches the name, so it shows the service down the
moment allotd stops, and allotd signals `JobsChanged` when a lease starts, queues or ends, so the
panel follows at once. The KDE widget and every other client keep HTTP on 127.0.0.1.

```bash
busctl --user introspect tech.mehran.Allot /tech/mehran/Allot
```

| Symptom | Cause and fix |
|---------|---------------|
| The GNOME extension says allotd runs without the session bus | allotd was started without a session bus, for example inside a sandbox. The extension sees it from the PID in `allotd.lock`, offers Restart service, which asks systemd over the session bus to restart the unit (as `systemctl --user restart allotd` does), and never starts a second one. `logs/allotd.log` has a warning about the bus at startup; HTTP clients keep working. An allotd older than 0.6.0 writes no PID, so the extension shows it as stopped: `allot install` from the same release. |
| GNOME's Start service says to run `allot install` | The extension starts allotd only through its systemd user unit, by asking systemd over the session bus, and the unit is missing. `allot install` creates it. |
| `[todo] allotd at login` | No systemd user session, such as WSL without systemd. The line prints the commands. On WSL, set `systemd=true` under `[boot]` in `/etc/wsl.conf` and restart WSL. Clients still start allotd without the unit. |
| `systemctl --user list-units 'allot-*.scope'` lists nothing while a job runs | `linux.scopes` needs cgroup v2 and a systemd user session; without them leases follow the process tree. See Configuration. |
| `allot: command not found` | `~/.local/bin` is not on `PATH`, or it did not exist during the install. Add `~/.allot/bin` to `PATH`, or create the folder and install again. |
| `version GLIBC_2.xx not found` | The system's glibc is older than 2.35. Build from source there. |
| The GNOME extension is not listed after installing it | The shell only finds a new extension when it starts: log out and in, then `gnome-extensions enable allot@mehran.tech`. |
| The GNOME extension shows an error | `gnome-extensions info allot@mehran.tech` shows its state, and `journalctl --user -b /usr/bin/gnome-shell \| grep -i allot` the reason. |
| The KDE widget is not in Add Widgets, or does not change after an upgrade | Plasma reads packages when it starts, so a replaced widget loads at your next login: log out and in. `systemctl --user restart plasma-plasmashell` loads it sooner, but on one machine with an NVIDIA driver it hung the panel until the next login, which is why `allot update` never does it. |
| After `allot update` the GNOME extension or KDE widget is still the old version | `allot update` said "it loads at your next login" for each panel it replaced: the shell cannot reload an extension and Plasma does not reload a widget. A panel that came from a store is left to the store, and `allot update` says so. |
| The KDE widget misbehaves | `journalctl --user -b -u plasma-plasmashell \| grep -i allot`. |
| The widget or its notifications have a generic icon | The `allot` icon comes from `allot install`. Install, then restart Plasma. |

To remove everything, take the panel package away first, since the KDE widget puts its
notifications file back each time it starts:

```bash
gnome-extensions uninstall allot@mehran.tech
kpackagetool6 -t Plasma/Applet -r tech.mehran.allot
allot uninstall
```

`allot uninstall` removes the `allot` icon and `~/.local/share/knotifications6/allot.notifyrc`;
`--purge` also removes `~/.allot` and `~/.config/allot.notifyrc`, your notification choices.

## macOS

Paths in this section start at your home folder, and the data folder is `~/.allot`.

The LaunchAgent `tech.mehran.allotd` does the logon task's job. `allot install` writes it to
`~/Library/LaunchAgents/` and loads it; `allot uninstall` removes it. Homebrew has no service for
Allot, so `brew services` does not list it.

```bash
launchctl print "gui/$(id -u)/tech.mehran.allotd"
launchctl kickstart "gui/$(id -u)/tech.mehran.allotd"
```

- It has no restart policy, like the logon task: the next client starts a crashed allotd. The
  menu bar app's Start Service uses the agent when it is there.
- `allotd.log` is in `~/.allot/logs/`, the same as on Windows.
- Homebrew's copy of the binaries is only what `allot install` copies from, so after
  `brew upgrade allot` run `allot install`, or run `allot update`, which brings `~/.allot/bin` to
  the latest release without Homebrew. Sessions run from `~/.allot/bin`.

While the kernel reports normal or warning memory pressure, admission counts only wired memory as
load, plus what leases reserved. macOS keeps memory full and compresses or swaps the rest on demand,
and it warns before it swaps for lack of memory. At the critical level it counts everything Activity
Monitor calls Memory Used. GPU jobs and benchmarks are stricter: for them that count starts at the
warning level (see [Memory pressure](#memory-pressure)). So the Resources card's RAM bar can run
past its headroom while jobs still start. Wired memory includes
a model a local LLM server has loaded. A running GPU lease's memory can count twice, as wired and
as reserved, so other leases wait more than they need to until it ends.

| Symptom | Cause and fix |
|---------|---------------|
| `brew` refuses the tap, formula, or cask as untrusted | `brew trust --tap meh7an/allot`. |
| "Apple could not verify Allot" | The app is signed ad hoc: 0.10.0 or older, or a build of your own. System Settings > Privacy & Security > Open Anyway, once per version that came from a download; an update the app installs itself does not ask. A release from 0.11.0 on should never say this; see Signing the Mac downloads. |
| An update fails with "the downloaded app is not signed by the developer who signed this one" | The running app has a Developer ID signature and the download has another team's or none, such as a local or ad hoc build served through `ALLOT_UPDATE_BASE`. Nothing was replaced. To test such a build, start from an ad hoc app, or install it by hand. |
| The app says "Install Allot \<version\> by hand" | macOS refused the swap, and the administrator retry was cancelled or failed too. The old app keeps running; the banner and Settings > Service give the reason, Show in Finder (the checked new app), Release Page and, when App Management was the refusal, a button for Privacy & Security. Quit Allot, drag the new app into Applications, and open it. |
| `allot update` ends with "Allot.app has not brought ... within 180 s" | The app took the hand-off but did not finish: an administrator prompt left unanswered, or its hand-over card is waiting for you. Open the app to see why. |
| The app says to move it to Applications | It runs from a copy macOS moved aside, which cannot launch at login. Move it to `/Applications`. |
| Login Items lists an unidentified `allotd` | That is the LaunchAgent. Turning it off stops allotd starting at login; clients still start it when needed. |
| The app shows the service down right after installing | The app's first run installs the binaries it carries; see `~/.allot/logs/app-update.log`. An app older than 0.7.0 carries none: run `allot install`. |
| "Service 0.5.0 is older than this app" in the panel | `~/.allot/bin` holds an older build, such as after an `allot install` from an older release. Update Service installs the app's own; it never replaces a newer one. |
| "The service wasn't updated" | The app's `allot install` failed or left an older allotd; the notification's Open Logs shows `app-update.log`. Update Service tries again. |
| A session says no lease ending would make room | Wired memory or the request's own size is in the way; `allot status` shows the memory. Unload the local model, or lower the request. |

To remove everything:

```bash
allot uninstall
brew uninstall --cask allot-app
brew uninstall allot
```

`--purge` on the first command also removes `~/.allot`.

## Commands a lease keeps

While a session holds an active lease, the PreToolUse hook binds every Bash and PowerShell call
to it, not only the commands the rules call heavy: a heavy command to the lease that covers it,
any other to the session's newest granted lease. The binding's root is the first new child of the
session's `claude.exe` after the hook reported the call. A lease keeps one binding per call, so
calls that run side by side all keep it.

- The lease stays active while any bound command may still run, a `bash script.sh` the rules do
  not know, a background call, a dev server or a watcher included. `leases.idle_release_secs`
  ends it only once none runs and the session has been idle that long; a lease no call was bound
  to needs only the idle session.
- A light call waits on allotd at most about 150 ms (50 ms to connect, 75 ms per request). When
  allotd is slower, down or stopped, the call runs unbound, with no warning.
- A call that only asks the user (`allot kill`, `allot remove`, `allot daemon stop`) binds
  nothing.
- On Linux with `linux.scopes` on, the shell of every bound call moves into the lease's scope.
- `logs\allotd.log` has a "command reported" line for every bound call.

## Guarding a script's launches

The PreToolUse hook sees only the command line Claude runs, not what a script starts later. A
script that launches jobs itself, such as a loop that starts one run after another, runs each
launch through `allot guard --lease <id> -- <command>`:

1. The guard finds its session from `CLAUDE_CODE_SESSION_ID` and `CLAUDE_PID`, which Claude Code
   sets for every Bash and PowerShell call and which reach every process below it, even one cut
   from the tree. Without them it uses its nearest `claude` ancestor.
2. allotd accepts only an active lease of that session (`POST /leases/{id}/guard`). Otherwise
   the guard exits 125 and the command does not run, so the loop stops launching once its lease
   ends. With allotd down nothing runs either.
3. The guard's own process becomes a root of the lease, and the command runs as its child,
   with its exit code passed on (127 when the program is not found). While it runs the lease
   stays active, its tree counts in the session even where it no longer reaches Claude Code,
   and Kill ends the command while the guard itself exits with the command's code.

The hook never denies what a call runs through `allot guard`, since the guard checks the lease
itself, and binds the call to that lease. Other commands on the same line are judged as usual.
On Linux the guarded command does not move into the lease's scope of its own: the call's shell
does when the hook bound the call.

## Stopping a job

Kill (in the flyout, or `allot kill <id>`) works on an active lease, whichever session holds it:

1. allotd looks up every process tree the lease is bound to (see Commands a lease keeps): one
   per reported call that still runs, and the command below each `allot guard`.
2. A root that is protected (Claude Code and its ancestors, `allotd`, `allot`, `allot-mcp`) or
   that started before its call was reported spares only its own tree. allotd refuses, and the
   lease stays, only when no tree can be ended for that reason.
3. Otherwise the lease ends as killed, and each tree is ended root first; a guard's tree is
   ended below the guard, which then exits with the command's code. A Claude Code session
   inside a tree, such as a `claude -p` the command started, is spared with everything below
   it, whether or not it holds a lease. When nothing is bound or every root has already
   exited, the lease still ends and nothing is terminated; the response says so.

A session's agent cannot run `allot kill`, `allot remove` or `allot daemon stop` on its own:
the PreToolUse hook asks you first, since each can end another session's job or stop allotd
for every session.

On Linux with `linux.scopes` on, a lease's command also runs in its own systemd scope, and Kill
ends every process in that scope at once (`cgroup.kill`), then anything of the tree that started
before it moved into the scope. A scope that holds a nested Claude session or an allot binary is
left to the tree kill, which spares them. Releasing a lease never ends what still runs in its
scope, such as a job started in the background.

On Windows with `windows.strict_jobs` on, Kill also ends what a command moved out of its tree:
processes in the session's job whose parent exited, such as the script of `bash script.sh`
(Git Bash's runtime cuts it from the tree) or a `start` launch, that started after the lease's
first report. One that started while a command of another lease of the same session ran may be
that lease's, so it is left running.

Each session in `GET /snapshot` lists `gaps` while a bound command runs and allotd knows the
measurement may miss load: `no_holder_job` (Windows, the session runs without a strict job),
`left_job` (Windows, a process of the command runs outside the job, as the Microsoft Store
`pwsh.exe` does), or `launcher` (`wsl`, `docker`, `podman`, `schtasks`, `systemd-run`,
`launchctl` and similar run load where no session's processes are). `GET /ui/state` carries the
same list, and the panels show it as a warning mark on the running job's strip, with the cause
when you point at it. On Linux and macOS a process whose parent exited still counts in its
session through the Unix session ID of the call's shell, and on Linux through the lease's scope.

Remove (`allot remove <id>`) ends a queued lease before it starts. Either way the session gets
a notice through its next Bash or PowerShell call (PostToolUse), the next turn (UserPromptSubmit:
your next message, or the turn a finished background command starts) or an MCP tool result,
whichever comes first, and Claude tells you and asks whether to retry or skip. The notice is
delivered once. `allot status` lists the kills and removals of the last hour, marked "session
not told yet" until one of those delivered it.

## Work with no lease

allotd watches each session that holds no active lease. When its 10-second average stays at or
above `leases.unleased_cores` (2.0) for `leases.unleased_secs` (60), counted from the end of its
last active lease at the earliest, it raises one notice for the episode: the session's average
cores over that time and its busiest process. A queued lease does not stop the watch. The
session must stay below the threshold for the same time before it can be told again.
`leases.unleased_secs = 0` turns the watch off. Load allotd cannot attribute to a session (a
container, a service) is never warned about.

- **The session** hears it once, through the same hooks as a kill: "Allot saw this session keep
  about 3.5 cores busy with no active lease for 1m 15s, ...". The skill has Claude lease the work
  or check that a stopped task really ended, and say so in one line.
- **`allot status`** lists the episodes of the last hour under "work with no lease", marked
  "session not told yet" until the hooks delivered them.
- **The panels** show a No lease line while the episode lasts, after the Idle line: the count,
  each session's short ID and usage, and per session its project, cores, how long, the busiest
  process and whether Claude was told when you point at it. The line goes once the session has
  stayed quiet for the hold time, or at once when it takes a lease. allotd keeps the open episodes
  in memory, so after an allotd restart the line comes back only when the watch tells the session
  again.
- **The notification** "Work with no lease" (Panel page > Notifications, off by default;
  `notifications.unleased_load` in `tray.json`) raises one per episode.

Only one allotd runs per user: a second one finds `allotd.lock` taken and exits. When allotd
stops without `allot daemon stop` or a panel's Stop service, such as a crash or ending it in Task
Manager, it is down only for a while: a session holding a lease starts it again on its next heartbeat (within about 20 s),
and any session does on its next tool call. After `allot daemon stop` no session starts it.

## Automatic leases

With `hook.automatic_leases` on (off by default; Settings, Service, Automatic leases), the
PreToolUse hook takes the lease for a heavy command itself, so Claude does not call
`acquire_lease` for it, and Allot ends the lease with the command.

- **What gets one.** Every Bash and PowerShell command the classifier calls heavy, in the
  foreground, in the background and from a subagent: one `normal` lease per command, sized by its
  class, history and pins, with no grace time before the next command. A covering lease the
  session asked for itself is used first.
- **What stays explicit.** Benchmarks (`benchmark_exclusive`), custom sizes, presets, pins, and
  scripts or tools the rules do not recognize: Claude still calls `acquire_lease` for those before
  the command, and `release_lease` after it.
- **How Claude knows.** `allot-mcp` reads the setting when the session starts and, while it is on,
  adds "Automatic leases are on" and what it means to the MCP server's instructions. Without that
  line Claude leases first, as an Allot without the feature needs, so a session started before you
  changed the setting keeps the old behavior. That is safe: with the setting off the hook blocks the
  command and says what to do, and with it on a lease Claude took first is used first.
- **No room.** The hook waits up to `hook.wait_secs` (60, at most 120) with the status "Allot:
  checking this command (may wait for room)". Then it blocks the command and names the queued
  request's lease ID. Claude says in one line what it waits for, waits with `acquire_lease` and
  only that ID, and runs the same command again; that run takes the lease, and Allot ends it with
  the command. If you remove the request, Claude does not run the command and says it was
  cancelled. A request nobody takes up expires like any queued lease.
- **How it ends.** With the command: the hooks tell allotd when a call ended, went to the
  background, was denied, or when a turn (Stop, SubagentStop, Interrupt) is over, and allotd
  watches the command's process only for a background command and one no hook reported. A lease
  that sees no command within 30 minutes of its tool call, for example behind a permission prompt
  left open, ends as expired. If only `claude.exe` is killed the lease follows its holder and the
  command runs on without one. On Linux automatic leases get no systemd scope yet.
- **Where you see it.** `allot leases` marks it `[auto]`, the panels show an Auto chip, and a
  lease that ended without its command running holds as "Ended by allotd" with the reason, for
  example "its command never started". `allot doctor` shows the setting, the hook's wait and which
  end-signal hooks are registered.

Going back to an older Allot needs the setting off first: see Going back to an older version.

## Fail-open behavior

For a heavy command, the hook asks allotd for the session's leases with a 1 s budget (300 ms to
connect). A light command never waits longer than about 150 ms and never warns: it runs unbound
(see Commands a lease keeps). When the heavy check fails (allotd down, starting, or answering
with an error):

- `hook.fail_open = true` (default): the command runs, and the session shows the warning
  "allotd is unavailable, `<command>` runs unchecked: <reason>". Nothing is coordinated until
  allotd is back.
- `hook.fail_open = false`: the command is denied, and Claude is told to ask you to run
  `allot daemon start`.

The hook also never blocks on its own failures: unreadable input, an invalid config, or
wrong arguments produce a warning and let the command through. It always exits 0, so a
broken `allot.exe` cannot block every shell call.

## Admission

A lease starts when its profile fits in the room, and queues otherwise. allotd measures the room
from each one-second sample:

- **Usable capacity**: each resource's total, less `admission.headroom_pct` (15% by default),
  which no lease gets.
- **Background**: the machine's 10 s average CPU load, and the RAM, GPU load and VRAM in use,
  outside the sessions that hold active leases. Memory the OS can reclaim does not count.
- **Leases**: each active lease's reservation, plus what its session uses beyond it (see Live
  overrun below).

What is left is free. The queue is first in, first out: a later, smaller lease starts ahead of
a waiting one only when that does not delay it (backfill), so nothing starves. `can_fit`
answers from the same room without reserving anything.

### Memory pressure

macOS only. `sysctl kern.memorystatus_vm_pressure_level` prints the level: 1 normal, 2 warning,
4 critical.

| Level | Builds, tests and other jobs | GPU jobs and benchmarks |
|-------|------------------------------|-------------------------|
| Normal | Only wired memory counts as taken | The same |
| Warning | The same as at normal | All memory in use counts as taken |
| Critical or unknown | All memory in use counts as taken | The same |

A GPU job is one that asks for VRAM or for at least 5% GPU load, in its class, preset or custom
size; a smaller load is what history measures in an ordinary build. Every lease counts for both
kinds of job, so neither takes RAM promised to the other.

A GPU job that waits for the pressure to fall says "macOS memory pressure is at warning", has no
wait estimate for that, and keeps its place: a later job starts ahead of it only if both fit at
normal pressure, or if it ends before the GPU job could start. A waiting benchmark holds back all
but small jobs, as at any level. Sizes learned or pinned are capped at what the machine can free at
normal pressure.

### Minimum cores

When not all the cores a normal lease asks for are free, it starts on the free cores, rounded
down to a tenth, as long as that is at least its minimum. Its reasons say "granted 5.6 of 8.0
cores", `allot status` shows "5.6 of 8.0 cores", and the panels "5.6 of 8 cores". Nothing caps the command: it runs all its threads on fewer reserved cores and takes
longer, and its expected run time stretches by asked over granted cores. A shrunk lease grows
back only when its run measures above what it holds (see Resizing a running lease), never just
because cores freed up. Below its minimum the lease waits, and the reason says
"cores: 8.0 requested (at least 4.0), 2.4 free (...)". RAM shrinks only with a minimum of its own
(see Minimum RAM), GPU and VRAM are all or nothing, and a `benchmark_exclusive` lease always waits
for its full request.

The minimum is the first of:

1. `min_cores` in the `acquire_lease` or `can_fit` request;
2. `min_cores` of the class or preset in `config.toml`;
3. half the class or preset's cores, at least 1 core (all of them under 1 core).

A custom profile without `min_cores` takes rule 3 from its own cores: half of them, at least
1 core. `allot classes` shows each class and preset minimum (light 1, cpu_heavy 4, gpu_heavy 1,
mixed 3, cpu_small 1, cpu_medium 2, gpu_small 1, quick 2, low_impact 0.25 by default).

### Minimum RAM

RAM fits whole unless something names a minimum: `min_ram_mb` in the request, else `min_ram_mb` of
the class or preset, set in `config.toml` or in Settings > Sizes ("Minimum memory": Wait for all the
memory, or Custom). There is no default, and `allot classes` does not show it. With one, a normal
lease whose RAM is not all free starts on the free RAM, rounded down to 256 MB, as long as that is
at least its minimum (the minimum itself when rounding would go below it). Cores and RAM shrink
independently: "granted 5.6 of 8.0 cores and 2.0 of 4.0 GB RAM". `allot status` shows "2.0 of 4.0
GB", and `GET /leases` carries `asked_ram_mb` beside the reserved `profile.ram_mb`. Below the
minimum the lease waits: "RAM: 4096 MB requested (at least 2048), 1000 MB free".

Nothing holds the command to the RAM it got (but `linux.enforce_memory`, when on, throttles it
there), so name a minimum only for a command that can run narrower, and lower its `-j` or
`--test-threads` to fit the grant. What its session uses beyond its RAM counts as overrun, and
a lease whose use rises above what it holds grows back toward what it asked for as RAM frees (see
Resizing a running lease). Its expected run time stretches
by asked over granted RAM when that is more than its cores' stretch. Its run stays out of the job's
history, since a narrowed command shows less than the job needs; `allot history <job>` marks it
"(short of RAM)".

### Learned estimates

Every released lease records what its session used, keyed by the command and its directory
(the fingerprint in `allot history`). The next request with the same fingerprint, from
`acquire_lease` or `can_fit`, is estimated from that job's newest 20 clean runs: runs that did
not overlap another lease of their session, did not start with less RAM than they asked for, and
were not killed.

- **Raising.** A value whose p90 over those runs is above the request is raised to that p90,
  capped at what the machine can free: "cores 11.2 from p90 of 4 past run(s) (declared 8.0)".
- **Lowering.** With `estimates.lower` on and at least `estimates.min_runs` (3) clean runs, a
  value the runs used less of is lowered to what they used plus `estimates.margin_pct` (10%):
  cores, GPU and VRAM from their p90, RAM from the highest peak. "cores 2.2 from p90 of 3 past
  run(s) plus 10% (declared 8.0)". With fewer runs the reason says "2 past run(s) stayed within
  the declared profile; lowering waits for 3 runs".

Lowering never goes below 0.25 cores and 256 MB, or below a `min_cores` or `min_ram_mb` the
request itself named; a class or preset's minimum does not bound it ("cores 0.25, the floor (...)"). Run time
never lowers. GPU and VRAM lower only when some run measured them, since macOS reports no
per-process VRAM. Lowering never makes a request low impact: if it would, RAM stops at 257 MB.
A benchmark never lowers. The minimum of a lowered lease is the lower of its minimum and its
lowered cores, so it rarely shrinks further.

Lowering also corrects jobs whose work runs outside their Claude session, such as tests in
Docker or WSL containers: that load already counts as background, and a reservation lowered to
what the session measured stops it from counting twice.

`release_lease` returns what the run used (`run`) and what the next run of the command would
reserve (`next`). `allot history` shows the median, p90 and max of each job, and the panels show
the median and max under a recently finished job with 2 or more runs.

### Live overrun

A reservation is an estimate, and a job can use more. Each session that holds active leases
counts at the larger of its leases' cores and its 10 s average cores, and at the larger of their
RAM and its current RAM (only the part the OS cannot reclaim). What it uses beyond its
reservations is taken from the room and charged to its lease granted last, until that lease
ends. Use below a reservation holds its cores until allotd lowers the lease (see Resizing a
running lease). GPU load and VRAM count at their reservations, with no overrun.

For its first 15 s after the grant, a lease whose cores history lowered counts at its declared
cores, because the 10 s average has not caught up with its load yet.

### Resizing a running lease

With `resize.enabled` on, allotd checks each active normal lease `resize.delay_secs` (300) after
its grant, then every `resize.interval_secs` (120), reading the 10-second averages of the last
`resize.window_secs` (120) of its session's cores, and the memory it held over them. Cores are
lowered and grown, RAM only grows, and GPU and VRAM keep their reservations.

- **Lowering.** When the window's mean, and every 10-second average in it, stay
  `resize.gap_pct` (30%) or more below the reservation, the lease goes to the mean plus
  `resize.margin_pct` (25%), rounded up to half a core, never below its minimum cores. Queued
  leases can start on the same sample.
- **Growing.** When the window's mean is above the reservation (single averages may dip), the
  lease grows to the mean plus the margin, rounded up to half a core, never past the cores it
  asked for. So only a lease shrunk at its grant or lowered before grows. It takes its own
  overrun plus room free now, and never room the queue head is planned to start in; with less
  room it grows to what fits, rounded down to a tenth.
- **Growing RAM.** With `resize.ram_enabled` on, a lease that started on less RAM than it asked for
  (see Minimum RAM) grows when the most it held in the window is above its reservation: to that peak
  plus `resize.ram_margin_pct` (25%), rounded up to 256 MB, never past the RAM it asked for, and
  into the same room as cores, rounded down to 256 MB when that limits it. A spike that ended before
  the window does not count. The memory is the lease's own where allotd measures it (a Linux
  scope) and its whole session's elsewhere, Claude Code included; a peak that may be incomplete counts too, since the lease needs at least that much. One
  check can change cores and RAM, and is then one resize with one note.
- **Never resized:** a `benchmark_exclusive` lease; the cores of a lease whose minimum equals them,
  as when the request set `min_cores` to its cores (its RAM still grows when it is short); and a
  sample that may be incomplete: another active lease in the same session, no bound command still
  running, a measurement gap (see Stopping a job), or the session missing. An incomplete sample
  empties the window, so a check needs a whole clean window again. The RAM window is emptied by the
  first two only.

Each resize is stored on the lease (`resizes` on `GET /leases`: when, from and to cores, the
cause and the measured cores, and the same for RAM when it changed) and logged as "lease resized" in `allotd.log`. The lease's
history works as before: its run records what its session used.

The session hears it once, through the same hooks as a kill: "Allot lowered lease 42 (`cargo
test`) from 8.0 to 3.5 cores: it used about 2.6 cores for the last 2 min. The command keeps
running and nothing needs doing." (or "raised", and "from 2048 to 4096 MB of RAM" for RAM). The
panels show it on the running job's card:
"Lowered 8 → 3.5 cores · used ~2.6", with the old detail and when allotd resized it when you
point at it. `allot status` shows the lease's current cores.

**Answers.** A resize is already done, and leaving it unanswered accepts it. Three answers change
it, from the card's More, Keep and `Pin <asked> cores` buttons (shown after allotd's own resize,
until the run is held, pinned or ends; More only while the lease holds less than it asked), from
`allot answer <id> more|keep|pin [--cores N] [--ram-mb MB]`, or from the session through the `answer_resize`
MCP tool:

| Answer | What it does |
|--------|--------------|
| More | Grows to `--cores` and `--ram-mb` (default: what the lease asked for) as far as free room allows, never into room the queue head waits for, then holds the run. What the lease asked for stays as it was. |
| Keep | Goes back to the cores and RAM before allotd's last resize, never below the minimums and as far as room allows, then holds the run. After a raise that is a step down. |
| Pin | Stores `[[resize.pins]]` for the job (its fingerprint, `--cores` and `--ram-mb`, default what the lease asked for) in `config.toml`, then takes that size as far as room allows. |

A held run is not resized again, either way, until the lease ends. A pinned job's later leases
reserve the pinned cores and RAM in place of history's ("this job is pinned to 6 cores and 4096 MB
RAM"), capped at what the machine can free, and are never lowered; they still grow back up to the
pin. A pin without RAM leaves RAM to the request and its history. `allot pins` lists the pins,
`allot pins set '<job>' <cores> [--ram-mb MB]` adds or changes one (its RAM stays when none is
given), `allot pins remove '<job>'` unpins it, and Settings > Admission > Pinned jobs edits their
cores and removes them.

An answer from a panel or `allot answer` is the user's, and the session is told of any resize it
made ("The user kept the size of lease 42 ..."); the session's own answer is not echoed back. The
route is `POST /leases/{id}/answer` with `{"answer": "more"|"keep"|"pin", "cores": N, "ram_mb": N}`,
the sizes optional, and
`?session=<id>` when the holder answers; GNOME uses the D-Bus method `Answer(x lease, s request)`
with the same body as JSON. It returns 403 for another session's lease, 409 for a lease that is
not active or never resizes, 422 for a size that is not a positive number or a More that is above
neither the current cores nor the current RAM, and 404 for an unknown lease. allotd logs each as "resize answered".

### Reading a queued reason

A shortfall names each part of what is not free. On 16 cores, for example: "cores: 10.0
requested (at least 6.0), 5.7 free (2.0 held by 1 lease, 3.5 more in use by lease 1, 2.4 in use
outside leases)".

| Part | Meaning |
|------|---------|
| `(at least 6.0)` | The lease's minimum cores, or its minimum RAM in MB; even that does not fit yet. |
| `2.0 held by 1 lease` | Reservations of active leases. |
| `3.5 more in use by lease 1` | That lease's session uses more than it reserved (live overrun). "by lease 2 and 1 other" when several do. |
| `7.6 more held by lease 1 for its first 15 s` | A lowered lease's start-up hold. |
| `2.4 in use outside leases` | Background: load from no leased session, such as another program or a job's containers. |
| `RAM: ... MB free (2000 MB more in use by lease 1)` | A session holds more RAM than its leases reserved. |

## Troubleshooting

| Symptom | Cause and fix |
|---------|---------------|
| A session's heavy command is "Blocked by allot", but the session has no `acquire_lease` tool | The session started before the MCP server was registered, or with `--strict-mcp-config`. Start a new session. |
| Windows: CMake, Node or another tool in a session fails with `AssignProcessToJobObject: (50) The request is not supported.`, while it works in a terminal | The session's `claude.exe` is in about 100 nested jobs, the most Windows allows, and every command it starts inherits them. Restart that Claude Code session; nothing else clears it. `allot doctor`, run in the session, shows how many levels are left (`job nesting`), and the hook warns before a heavy command once fewer than 16 are. Up to 0.11.0 `windows.lease_peaks = true` caused this with one job per lease: remove it from `config.toml`. allotd itself still adds one level to each open session every time it starts. |
| Every heavy command runs with the "runs unchecked" warning | allotd is down. `allot daemon status`, then read the end of `logs\allotd.log`. |
| allotd exits right after starting | `logs\allotd.log` says why. "another allotd is already running": one is up already. "binding 127.0.0.1:<port>": another program has the port, so set `[daemon] port` in `config.toml`. A config error names the file and key. |
| `config REJECTED` in `allot status` | `config.toml` has an invalid value; allotd keeps the previous config until the file is valid again (checked every 5 s). The message names the key. |
| Nothing can reach allotd after a port change | allotd keeps its old port until it restarts, but clients read the new one at once, `allot daemon stop` included. End `allotd.exe` in Task Manager, then run `allot daemon start`. |
| 401 errors | The token in `token` does not match allotd's. Clients re-read the file once, and allotd re-reads it when a request brings another token, so a replaced file takes effect without a restart. If it persists, check that `token` is readable and not empty. |
| A lease stays queued | `allot leases` shows what is ahead, and its reasons what is not free (see Reading a queued reason). A `benchmark_exclusive` lease drains the machine and then waits up to `benchmark.max_quiet_wait_secs` for quiet. Leases of sessions that ended expire within a second (holder process gone) or after the heartbeat TTL (60 s). |
| `allot install` lists files "still in use" | Old binaries that running sessions or allotd still hold. They are harmless and are deleted by the next install once nothing uses them. |
| `%USERPROFILE%\.resources-helper\` is still there after the upgrade from Resources Helper | Sessions that were open during the upgrade still run its `rh-mcp.exe`, which reads its `token` and `config.toml`. Restart them and run `allot install` again; it deletes the folder once nothing runs from it. A "kept ... exists already" line means the new folder already had that file, so the old one was left for you to compare. |
| A session started before the upgrade says its tools come from `resources-helper` | That is its old MCP server, which works against the new allotd until the session restarts. New sessions get the `allot` server. |
| Copying a build over `bin\allot-mcp.exe` fails | Running sessions hold it open. Use `allot install`, which renames the old file aside first. |
| No tray icon after `allot install` | The install prints why. "exited at once" means another copy of the tray app holds its single-instance place, such as a development build: quit it from its tray menu, then start `bin\tray\allot-tray.exe`. Otherwise read `logs\tray.log`. |
| The flyout says "Service needs an update · run allot install" | allotd is older than the tray app. Run `allot install` from the same release. |
| The tray app does not start at logon | Launch at logon is off in its tray menu, or disabled in Task Manager's Startup apps. Turning it on in the tray menu clears Task Manager's mark. |
| Kill shows a red refusal | The bound process is protected or older than the command (see Stopping a job). The lease keeps running; end the process yourself if you must. |
| The setup says Allot could not be installed | `%LOCALAPPDATA%\Programs\Allot\install.log` holds the output of `allot install`, which names the step and the error. Running the setup again is safe. |
| The install log says "claude was not found" for the MCP server | It wrote the entry to `~/.claude.json` itself. To have `claude mcp add` do it, set `ALLOT_CLAUDE` to the full path of `claude.exe` (or `claude.cmd`) and run `allot install` again. |
| `[todo] MCP server` | `claude mcp add` failed, or `~/.claude.json` could not be written; the line says why. Run the printed `claude mcp add` yourself. |
| `[check] Hooks` | `~/.claude/settings.json` is not valid JSON or has an unexpected shape, so it was left alone. Fix the file and install again, or add the printed entries yourself. |
| "also has its own copy of the rule" | CLAUDE.md has a copy pasted by hand and edited since, which the install does not touch. Delete that section; the import brings the current rule. Backups of edited files are beside them as `<name>.allot-backup`. |
| `[todo] allotd at logon` | `schtasks` refused the task; the line says why, and the printed PowerShell registers it by hand. A task named `allot` that starts another `allotd.exe` is replaced by the install, and never removed by the uninstall. |
| Registering the logon task fails with "Access is denied" | Fall back to the per-user Run key, which also needs no admin: `New-ItemProperty -Path HKCU:\Software\Microsoft\Windows\CurrentVersion\Run -Name allot -Value '"C:\Users\<you>\.allot\bin\allotd.exe"'`. |
| Terminal sessions see a different daemon, token, or database than desktop sessions | Something wrote under `%LOCALAPPDATA%` from inside the Claude desktop app, which MSIX redirects to `%LOCALAPPDATA%\Packages\Claude_pzs8sxrjxfjjc\LocalCache\Local\`. Only `%USERPROFILE%\.allot\` is shared. Stale copies in the package folder are safe to delete. |

## Shutdown and crashes

A stop (`allot daemon stop`, `allot install`, `allot uninstall`, or Ctrl+C) answers every open
acquire wait at once: the lease stays queued, and the verdict tells the session to resume it with
`lease_id` once allotd is back. The stop then takes about a second.

Windows ends allotd without a graceful shutdown at logoff and shutdown, and a crash does the
same. Nothing is lost: SQLite runs in WAL mode, and on the next start allotd restores the queued
and active leases it had, keeping their grant times. Leases whose holders are gone expire on
the first sample. A run that spans a restart records no job history.

## Updates

allotd asks GitHub once a day whether a newer release exists, and `allot update` installs it. The
daily request is the only thing Allot sends off the machine, and `update.check = false` stops it.
Nothing installs by itself: a panel's Update button, or `allot update` in a terminal, starts the
install. For what a user sees and runs, see [install.md](install.md#updating).

### The daily check

- **Schedule.** The first check comes 5 minutes after allotd starts, so a start at login does not
  race the network coming up. After a check that worked the next is 24 hours away, after one that
  failed 1 hour. allotd looks at the wall clock every 60 seconds, so a laptop that slept through
  the day checks when it wakes. `POST /update/check` (below) or `allot update --check` asks at once.
- **What it sends.** One `GET https://github.com/meh7an/allot/releases/latest`. The answer is a
  redirect to `.../releases/tag/v<version>`, which is read and not followed. The request carries
  the User-Agent `allot-updater/<version>`, no cookies, no body, and nothing that names the
  machine, the user or what Allot did. GitHub sees the address the request comes from, as with
  any request. allotd reads `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` from its own
  environment; it does not read the Windows system proxy, so behind a proxy that is set only
  there the check fails until the variable is set or checks are turned off.
- **What counts as newer.** A stable release with a higher version than allotd's own. GitHub's
  `latest` skips drafts and pre-releases, so they never count unless beta releases are on (below).
- **A failed check** keeps the release found before, so a panel goes on offering it, and shows
  "Could not check for updates" with the reason. A check that finds no release that counts keeps
  what was known.
- **Off.** `[update] check = false` (Settings > Service > Updates) stops the schedule, answers
  `POST /update/check` and `POST /update/start` with 409, and puts `update.state` at `disabled`.
  `allot update` still works from a terminal. The setting is written only while it is off, so an older
  allotd, which rejects keys it does not know, still reads the file.

### Beta releases

`[update] beta = true` (Settings > Service > Updates, "Include beta releases") counts published
pre-releases such as `0.11.0-beta.2` too. It is off for everyone until turned on, also for an
install that is itself a beta. `allot update --beta` counts them for that run only.

- **What it sends.** The check asks `https://api.github.com/repos/meh7an/allot/releases?per_page=20`
  instead of `releases/latest`: still one `GET`, with the same User-Agent and nothing else. The
  answer lists the newest published releases. GitHub leaves drafts out of it, and a tag whose
  release is not published yet is not in it either. (`releases.atom` does name such tags, so
  it is not used.) GitHub answers 60 of these requests an hour per address and 403 after that,
  which shows as a failed check.
- **What is offered.** The highest version in the list, stable or not, so a beta leads to the next
  beta and then to its stable release. The tag decides: a version with a suffix is a beta,
  whatever the release page is marked as.
- **Changing it** makes allotd check again at once. Once it is off, a beta found earlier is no
  longer offered, even if that check fails. An installed beta stays until a stable release newer
  than it is out; nothing is downgraded.
- **The config file** holds `beta` only while it is on. An allotd before 0.11.0-beta.1 rejects the
  key, so turn it off before going back to one.

### The update itself

A panel's Update calls `POST /update/start`, and allotd starts `~/.allot/bin/allot update
--version <version>` for the release the last check found, so what was offered is what gets
installed, even when a newer release came out meanwhile. The run is detached from allotd, because the update restarts allotd
and the supervisors allotd runs under end whatever it started:

| OS | How the run is detached |
|----|-------------------------|
| Windows | A process of its own (`DETACHED_PROCESS`, a new process group) with no standard handle of allotd's; the logon task's job object lets it stay. |
| Linux | A transient systemd user unit (`systemd-run --user --collect`); where no user manager runs, a process group of its own. |
| macOS | A process group of its own, which launchd leaves alone when the job ends. |

Its output goes to `logs\update.log`, made new for every run that allotd starts. The run records
itself in `update-install.json`, and allotd reads that file for every `GET /ui/state`. A started
run that records nothing within 90 seconds shows as an install failure, with the last `Error:`
line of `update.log` as the reason. A record that says `installing` while its process is gone, or
that began more than 2 hours ago, shows as an install failure too: "the update did not finish". A
run that ended well still shows as installing for 2 minutes, while `allot install` restarts
allotd.

`allot update` downloads the release's archive and its `.sha256` from GitHub, checks the archive
against the checksum, and unpacks it. Limits: 256 MiB for a file, 4 KiB for the checksum, 1 GiB
and 1000 entries once unpacked, 5 redirects, 10 s to connect, 30 s without data, 20 s for a name
lookup and 15 minutes for a download. An archive entry is refused when its path leaves the
release's folder or appears twice, when a link points outside the folder, and when it is a device,
a pipe or another kind that is not a file, folder or link. After that:

- **Linux and macOS** run the release's own `allot install --from <folder>`, with `--no-claude`
  and `--no-autostart` where the install had neither. Panels Allot owns on Linux are replaced
  after it, and the desktop is never restarted.
- **Windows** runs `allot-<version>-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` with
  `/MERGETASKS` set to `claude` or `!claude` as the install was, waits up to 20 minutes, and reads
  `%LOCALAPPDATA%\Programs\Allot\install.log` for `Error:` lines.
- **macOS with Allot.app** hands the update to the app through
  `tech.mehran.allot://update?version=<version>` (found by reading the app's `Info.plist`, in
  `/Applications` or `~/Applications`) and waits 180 seconds. The app downloads the same archive,
  swaps its bundle, and installs its bundled service. An app from before 0.7.0 has no such URL;
  `allot update` then updates `~/.allot/bin` alone and says to update the app from the DMG or
  with `brew upgrade --cask allot-app`.

When it ends well, the run writes `succeeded` with notes and removes `updates/<version>/`; the
folders of other versions are removed when a run starts. A failed run leaves its folder until the
next run.

### Files

All in `~/.allot`:

| File | Written by | Holds |
|------|------------|-------|
| `update-check.json` | allotd | The last check: when it finished, the release found and its page, the error, the newest version a panel announced, and whether betas counted. |
| `update-install.json` | `allot update` | The last run that installed: `installing`, `succeeded` or `failed`, the version, the process id, start and end, the reason, and notes for panels. |
| `updates\<version>\` | `allot update` | The download and what was unpacked. |
| `updates\update.lock` | `allot update` | Held while a run is going, so a second run refuses with "another `allot update` is running". |
| `logs\update.log` | allotd, for the run it starts | Output of that run. A run from a terminal prints to the terminal. |

### Routes

All with the bearer token, on the port of `daemon.port`. Linux also has the D-Bus methods of
`tech.mehran.Allot1`, which take the same steps.

| Route | D-Bus | Answer |
|-------|-------|--------|
| `POST /update/check` | `CheckUpdate()` | 202 with the status; the check runs on in the background and the status says `checking` until it ends. 409 while checks are off. |
| `POST /update/start` | `StartUpdate()` | 202 with the status, which says `installing`. 409 when checks are off, a run is going, no newer release is known (the state must be `available` or `install_failed`), or `allot` is missing from `bin`. |
| `POST /update/announced` | `UpdateAnnounced(s json)` | 200 with the status; the body is `{"version": "0.7.0"}`. 422 for a body that is not that or a version that is not a release. 409 before any check has found a release. |

`GET /ui/state` carries the answer as `update`, which every panel, `allot status` and `allot
doctor` read, so they agree:

| Field | Meaning |
|-------|---------|
| `installed` | Version of the running allotd. |
| `state` | `unchecked`, `checking`, `up_to_date`, `available`, `installing`, `check_failed`, `install_failed` or `disabled`. The set is frozen: panels reject a value they do not know, so a new case gets a new field. |
| `latest`, `release_url` | The newest release any check has found. A failed check keeps them. |
| `checked_at_ms` | When the last check finished, successful or not. |
| `reason` | Why the last check or install failed. |
| `notes` | Lines for a panel to show as given, such as that a Linux panel loads at the next login. |
| `announce` | The release no panel has announced yet (see below). |

### One notification per version

When `announce` names a release, the first panel that sees it raises its notification, unless the
Panel page's Update available switch (`notifications.update_available` in `tray.json`, on by
default) is off, and tells allotd with `POST /update/announced`. `update-check.json` keeps the
version, so no panel notifies again for it; a newer release notifies once more. Panels show the
banner and the Settings card whether or not the notification is on.

### Testing against a release of your own

`ALLOT_UPDATE_BASE` replaces `https://github.com/meh7an/allot/releases`. `<base>/latest` has to
redirect to `<base>/tag/v<version>`, and the files lie at `<base>/download/v<version>/<file>`.
With beta releases on, `<base>?per_page=20` has to answer with a JSON list in the shape of GitHub's
API, of which `tag_name` and `draft` are read. The base must be `https`, or `http` for `localhost` and a loopback address only, with no credentials,
query or fragment; anything else makes every check fail with that reason. allotd reads it once, at
start, and Allot.app reads it from its own environment.

`.cargo/config.toml` sets it to `http://127.0.0.1:9/releases`, a closed port, so `cargo test` and
`cargo run` never reach github.com. `.github/scripts/serve-release.py <folder> <port> <tag>`
serves a folder of that shape on a loopback port (its list of releases is the folders in
`download`), and CI's `update` job uses it with
`test-update.sh` (Linux and macOS) and `test-update.ps1` (Windows): the job installs an older
release (0.6.0 unless `OLD_VERSION` says otherwise), starts allotd with a lease, updates it to
this tree's build, and checks that the lease survived the restart. A wrong checksum is tried first
and must change nothing. Then the allotd that update left, which has the routes above, updates
itself once more through `POST /update/check` and `POST /update/start` to a second build of the
tree one patch version higher: `build-next-version.sh` raises the version in the job's throwaway
checkout, and nothing is committed. `test-update.ps1` writes the real PATH and logon task, so it
is for CI's runners only.

### Troubleshooting updates

| Symptom | Cause and fix |
|---------|---------------|
| `allot update` says there is nothing to update | There is no `allot` in `~/.allot/bin`. Run `allot install` from a release folder, or the one-line install. |
| "another `allot update` is running" | One holds `updates\update.lock`, a panel's included. Wait for it; a run that died frees the lock itself. |
| A check with beta releases on fails with "answered 403" | GitHub's limit of 60 API requests an hour for your address, which others behind the same address share. allotd tries again within the hour. |
| "does not match its checksum" | The archive and its `.sha256` disagree. Nothing was installed. Run it again; if it persists, the release's assets are wrong, so report it. |
| A panel says the update did not finish | Read `logs\update.log` and `update-install.json`, whose `reason` says where it stopped. `allot update` in a terminal tries again with its output on screen. |
| Every check fails with a TLS or certificate error | The check trusts the operating system's certificates, not a list of its own. A minimal Linux image (a container) without the `ca-certificates` package has none, so install it. Behind a proxy that re-signs HTTPS, the proxy's certificate has to be in the system store. |
| `allot status` has no update line | It speaks only when a release is available, an install runs or failed, or the last check failed. While the install is current, nothing has been checked yet, a check runs, or checks are off, it says nothing. An allotd from before 0.7.0 says nothing either. |
| A panel says "the service is too old to check for updates" | allotd is older than the panel and answered 404 to the update routes. Run `allot install` from the same release. |
| `allot update` notes "the GNOME extension was not updated: gnome-extensions is not installed here" (or the KDE widget and `kpackagetool6`) | The binaries are installed; that panel was left as it was. Install the tool, or install `allot-<version>-gnome-extension.zip` or `allot-<version>-kde-widget.plasmoid` from the release by hand. |
| The GNOME or KDE panel is the old version after an update | Panels load at the next login, and one from a store is left to the store (see Linux). A panel the user never installed is not touched. |
| The setup, run by hand, over a newer install changes nothing under `~/.allot` | `allot install` refuses to go back (see install.md, Going back). The setup still exits 0 and Apps & features lists the older version. Run the newer setup again. |
| After a Mac update, the app says "Install Allot \<version\> by hand" or `allot update` times out | See macOS. |
| allotd gets no CPU time under load, and the tray says the service is not answering (Windows) | A logon task from before 0.7.0 starts allotd below normal priority. `allot install` registers it again at normal priority. |

## Configuration

`config.toml` is optional; each table overrides the defaults field by field, and unknown keys
are rejected. `allot classes` prints the classifier rules and class profiles in effect.

| Key | Default | Meaning |
|-----|---------|---------|
| `daemon.port` | 47823 | Port on 127.0.0.1. A change needs an allotd restart. |
| `admission.headroom_pct` | 15 | Capacity kept free of leases (see Admission). |
| `estimates.lower` | true | Lower a request below what it declares once its past runs used less. Benchmarks never lower. |
| `estimates.min_runs` | 3 | Clean past runs of the same command in the same directory needed before anything lowers. |
| `estimates.margin_pct` | 10 | Added to what the runs used (p90 of cores, GPU and VRAM; highest peak of RAM). Never below 0.25 cores, 256 MB, or a `min_cores` or `min_ram_mb` the request names; run time never lowers (see Learned estimates). |
| `resize.enabled` | true | Resize a running lease to what it measures: lower one that settles well below its reservation, grow one that needs more into room free now. Never a benchmark, never below `min_cores`, never above the cores and RAM it asked for, and never while its measurement may be incomplete. |
| `resize.delay_secs` | 300 | How long after its grant a lease is first checked. |
| `resize.interval_secs` | 120 | How often a lease is checked after that. At least 10. |
| `resize.window_secs` | 120 | The stretch of 10-second averages each check reads. At least 10. |
| `resize.gap_pct` | 30 | A lease lowers only when the window's mean and every 10-second average in it stay this far below its reservation, as a share of it. Above 0, below 100. |
| `resize.margin_pct` | 25 | Added to the window's mean when a lease resizes; the new size is rounded up to half a core. |
| `resize.ram_enabled` | true | Whether a check may also grow a lease's RAM, back toward what it asked for. Nothing lowers RAM. Answers change RAM either way. |
| `resize.ram_margin_pct` | 25 | Added to the window's highest RAM when a lease's RAM grows; the new size is rounded up to 256 MB. |
| `resize.ram_floor_mb` | 2048 | Not used, since no resize lowers RAM: the least RAM one would lower a lease to. Not in the Settings window. |
| `[[resize.pins]]` | none | Pinned jobs: `job` (its fingerprint, the command, `\|` and its folder, as `allot history` prints it), `cores` and optionally `ram_mb`. Every lease of a pinned job reserves its cores, and its RAM when the pin has any, and is never lowered. Added by answering a resize with Pin or by `allot pins set`; the Settings window edits and removes them. Written whole. |
| `benchmark.quiet_cpu_pct`, `quiet_gpu_pct` | 10, 10 | Load a benchmark waits under. |
| `benchmark.quiet_secs` | 10 | How long the machine must stay quiet. |
| `benchmark.max_quiet_wait_secs` | 60 | After this, a benchmark is granted without quiet. |
| `leases.heartbeat_ttl_secs` | 60 | A lease without a heartbeat for this long expires. At least 10. |
| `leases.idle_release_secs` | 180 | An active lease ends once no command runs under it and its session has been idle this long, for holders that forget `release_lease`. 0 turns it off. |
| `leases.unleased_cores` | 2.0 | A session whose 10-second average stays at or above this many cores for `leases.unleased_secs`, with no active lease, is told so once through its hooks; a queued lease does not count. |
| `leases.unleased_secs` | 60 | How long a session must stay that busy before it is told, counted from the end of its last active lease at the earliest, and how long it must stay below it before it can be told again. 0 turns the warning off. |
| `retention.lease_days`, `history_days` | 30, 90 | Age at which ended leases and job runs are pruned (hourly). |
| `retention.keep_runs_per_job`, `max_job_runs` | 20, 5000 | Runs kept per job regardless of age, and in total. |
| `hook.fail_open` | true | See Fail-open behavior. |
| `hook.automatic_leases` | false | Whether the hook takes a lease for a heavy command itself and ends it with the command, instead of denying the command until Claude has asked for one. Foreground, background and subagent commands get one each, unless a lease of the session already covers them. With no room the hook waits up to `hook.wait_secs`, then blocks the command and hands its queued request to Claude, which waits for it and runs the command again. It takes only `normal` leases: a measurement that needs a quiet machine still needs Claude to ask for a `benchmark_exclusive` lease itself. In the Settings window (Service, Automatic leases). The Settings window writes the key only while it is on, and an older allotd rejects it: see Going back to an older version. `allot doctor` shows whether it is on. |
| `hook.wait_secs` | 60 | How many seconds the hook waits for room before it blocks the command and leaves the queued request to Claude. 0 to 120; 0 blocks at once. Used only while `hook.automatic_leases` is on, and in the Settings window under Advanced. The hook also never waits past the timeout it was registered with: without `--timeout` it assumes 10 s and waits at most 5 s, and with it at most `--timeout` minus 5 s (see `allot doctor`). The Settings window writes the key as soon as it is changed, so Reset removes it again. |
| `update.check` | true | Ask github.com once a day whether a newer release exists: one `GET` of `https://github.com/meh7an/allot/releases/latest` with the User-Agent `allot-updater/<version>`, no cookies and no machine identifiers. Off means allotd never contacts it. The Settings window writes the key only while it is off, so an older allotd, which rejects keys it does not know, still reads the file. See Updates. |
| `update.beta` | false | Count published pre-releases (betas) as releases, for the daily check and for `allot update`. The check then asks `https://api.github.com/repos/meh7an/allot/releases?per_page=20` instead. Turning it off keeps an installed beta until a newer stable release is out. Written only while it is on, since an allotd before 0.11.0-beta.1 rejects the key. See Beta releases. |
| `linux.scopes` | true | Linux: run each lease's command in a systemd scope of its own (`allot-<id>-<grant time>-<tag>.scope`), which gives its exact CPU time and memory and a kill that ends it at once. Needs cgroup v2 and a systemd user session; without them leases follow their process tree. |
| `linux.enforce_cpu` | false | Linux: cap a lease's scope at its reserved cores (`CPUQuota`). |
| `linux.enforce_memory` | false | Linux: throttle a lease's scope above the RAM it was granted (`MemoryHigh`); it is never killed for memory. A resize does not move the throttle. |
| `windows.strict_jobs` | true | Windows: put each session's `claude.exe` in a job its processes cannot leave, so load a command moves out of its process tree (the script tree of `bash script.sh`, `start`, `Start-Process`) still counts in the session, and Kill ends it. A program that asks to leave the job fails to start ("access denied"); turn this off if one does. Off lets processes leave, as before, and marks a running command's measurement incomplete. Applies to sessions allotd starts tracking afterwards. The Microsoft Store `pwsh.exe` always runs outside the job; while it runs under a bound command the measurement is incomplete. |
| `windows.lease_peaks` | false | Does nothing in versions after 0.11.0; remove it. It is still read, so a file with it stays valid. Up to 0.11.0 it gave each lease a job of its own, which stayed until the Claude session ended, and a long session reached Windows' limit of about 100 nested jobs (see Troubleshooting, error 50). |
| `[classes.<class>]` | built in | Profiles of `light`, `cpu_heavy`, `gpu_heavy`, `mixed`: `cores` (0 to 4096), `ram_mb`, `gpu_pct`, `vram_mb`, `est_secs`, `min_cores` (see Minimum cores) and `min_ram_mb` (see Minimum RAM). A table changes only the keys it names; without `min_cores`, the minimum follows `cores`, and without `min_ram_mb` there is no RAM minimum. |
| `[presets.<name>]` | built in | `cpu_small`, `cpu_medium`, `gpu_small`, `quick`, `low_impact`, with the same keys as a class. A new name adds a preset, which needs at least `cores` and `ram_mb` (GPU and VRAM default to 0, the run time to 300 s). |
| `[[classifier.rules]]` | built in | Heavy-command rules. A list here replaces the default list. |
| `classifier.light_flags` | `--help`, `-h`, `--version`, `-V`, `/?` | A command with any of these arguments only prints and exits, so it is light even when a rule matches it. A list here replaces the default list. |

### The Settings window

Each panel has a Settings window that edits every key above, plus the panel's own settings
(meters, notifications, and starting at login or Text size where the panel has them):

| Panel | Opens from |
|-------|------------|
| Tray app (Windows) | More options > Settings, the tray icon's menu, or Ctrl+, in the flyout |
| Menu bar app (macOS) | ⋯ > Settings…, the right-click menu, or ⌘, |
| GNOME extension | ⋯ > Settings, the right-click menu, or `gnome-extensions prefs allot@mehran.tech` |
| KDE widget | ⋯ > Configure Allot…, the right-click menu, or Ctrl+, in the popup |

Its pages are Panel, Admission, Sizes, Commands, Benchmarks, Leases and Service; each setting's
help line ends with its key.

- **Saving.** A single value is saved about 0.6 s after your last change, with no Apply button; a
  class, a preset or a rule is saved whole when you save its Edit dialog. A value out of range is
  shown under its field and never written; Escape in the field brings the saved value back.
- **allotd writes the file.** The panel sends the change; allotd checks it as it checks the file,
  writes `config.toml` atomically, keeps your comments and layout, and puts it into effect at once.
  Resetting a key removes it from the file, so later default changes reach it.
- **Lists are written whole.** The rules editor always writes the full `[[classifier.rules]]`
  list, so a list never replaces the defaults by accident; Use built-in rules removes the key,
  and deleting every rule writes `rules = []`. Built-in presets can be edited and reset, but not
  renamed or deleted.
- **What fits.** Admission and Sizes show how many jobs of each class fit on this machine now and
  with every lease ended, at full size and shrunk to their minimum cores (and minimum RAM, where
  one is set), for the values on screen, before they are saved.
- **Test a command.** On Commands, a command line shows the rule and class each of its commands
  gets, with the rules being edited (Bash; on Windows also PowerShell). The matching rule shows
  Matches.
- **Hand edits.** When `config.toml` changed by hand while a change waited, a banner shows the
  file's values and offers Apply my change or Keep file's values. While the file is invalid, or the
  service is stopped or not answering, allotd's pages are read-only; the Panel page keeps working.
- **Port.** A new `daemon.port` is saved at once and shows Restart needed until Restart service.
- **A held file.** "config.toml is open in another program that blocks changes" (Windows): close
  it there and try again.
- **Screen readers** hear, without moving focus, an error as it appears, a banner as it appears,
  All changes saved after a save, the result of Test a command, and notices such as a reset with
  Undo. Live sentences, such as the headroom sentence, are read where they stand. Rules move with
  Alt+Up and Alt+Down (Option on macOS) as well as their menu.

### Going back to an older version

An allotd that predates automatic leases does not start on a `config.toml` that names
`hook.automatic_leases` or `hook.wait_secs` (unknown key). Its hook then skips the lease check with
a warning, and heavy commands run with no lease. A running older allotd keeps its config and
reports it as rejected in `allot status`.

Before you install an older version, in the Settings window (Service, Automatic leases) press
Reset on Wait for room if you changed it (Advanced; it is greyed out once the switch is off, so do
this first), then turn Take a lease for heavy commands automatically off, which removes its key.
Or delete the `automatic_leases` and `wait_secs` lines under `[hook]` in `config.toml`. If you went
back first, do the same by hand, then `allot daemon start`.

## Resetting the database

This deletes all leases and job history; learned profiles start over.

1. `allot daemon stop`, which keeps sessions from starting allotd again.
2. Delete `allot.db`, `allot.db-wal`, and `allot.db-shm`.
3. `allot daemon start`. allotd creates the database and applies the migrations.

Sessions that still hold leases get "unknown lease" on their next heartbeat and drop them.

To reset the token, stop allotd, delete `token`, and start allotd; it writes a new one, and
clients read it on their next request.

## Logs

`logs\allotd.log` rotates to `allotd.1.log` ... `allotd.4.log` at 10 MB. `allot-mcp` writes its
diagnostics to stderr, which Claude Code captures with its other MCP server output. The tray
app writes `logs\tray.log`; More options > Open logs opens the folder.

## Releasing

Publishing the draft release is the one gate: nothing reaches a package manager before it.

1. `cargo xtask version 0.5.0` sets the version in the workspace, the crates' path dependencies,
   `Cargo.lock`, the tray and Mac projects, the Linux snippet in `docs/install.md`, the plugin's
   `plugin.json` and the MCP Registry's `server.json`, and moves
   `[Unreleased]` in `CHANGELOG.md` to a dated section. It refuses an empty `[Unreleased]` and a
   version that is not newer. GNOME's and KDE's metadata and the Windows installer get the version at packaging.
2. Review the diff, commit it, push `main`, and wait for CI. A test in CI's `check` job fails if
   the places disagree; `cargo xtask version --check` runs the same check locally.
3. `git tag v0.5.0` and `git push origin v0.5.0`. `release.yml` builds every platform and uploads
   to a draft release. Its `macos / sign` job waits for you: Review deployments on the run's page,
   then approve `macos-signing` (see Signing the Mac downloads).
4. Check the draft's assets, then publish it: click Publish, or run
   `gh release edit v0.5.0 --draft=false --latest`. It has to be a person's login, because an
   event caused by a workflow's `GITHUB_TOKEN` starts no workflow.
5. `distribute.yml` starts, using the copy at the tag. Read each job's result with
   `gh run view`.
6. Do what the `Manual stores for v0.5.0` issue lists, then close it.

| Channel | Job | Secret on `meh7an/allot` |
|---------|-----|--------------------------|
| Homebrew tap | `homebrew` | `TAP_DEPLOY_KEY`: private half of a write deploy key on `meh7an/homebrew-allot` |
| winget (`Mehran.Allot`) | `winget` | `WINGET_TOKEN`: classic token of `meh7an` with `public_repo` and `workflow` |
| npm (`@meh7an/allot` and its four platform packages) | `npm` | None; trusted publishing (OIDC), set on each package |
| crates.io (`allot-cli`, `allotd`, `allot-mcp` and five library crates) | `crates` | None; trusted publishing (OIDC), set on each crate |
| AUR (`allot-bin`) | `aur` | `AUR_SSH_KEY`: private half of an SSH key on Mehran's AUR account |
| MCP Registry (`io.github.Meh7an/allot`) | `mcp-registry` | None; GitHub OIDC |
| Manual stores issue | `checklist` | None; the job's own token |

### A pre-release

A version like `0.6.0-beta.1` goes through the same steps and reaches no channel. `cargo xtask
version 0.6.0-beta.1` sets every place except the install snippet in `docs/install.md`, which
keeps the last release, and leaves the notes under `[Unreleased]`, where `release.yml` reads
them. The draft is marked as a pre-release, and it stays one when published, so `distribute.yml`
skips it and the install scripts keep installing the latest release. Once published, it is offered
to the installs that have beta releases on (see Beta releases) and to nobody else. Anyone else
installs it from the release page's assets, or with `allot update --beta` from 0.11.0-beta.1 on.

To ship the checked pre-release, `cargo xtask version 0.6.0` promotes `[Unreleased]` with a
compare link from the last release, and its tag goes through the steps above.

### Signing the Mac downloads

`package-macos.yml` builds everything ad hoc in its `package` job, without secrets. For a tag, or
a hand run with `signed=true`, its `sign` job then signs `allot`, `allotd`, `allot-mcp`, the app
and the DMG with the Developer ID, has Apple notarize the app and the DMG, staples both, and
fails unless `codesign`, `spctl` and `stapler` accept the finished files. A tag never falls back
to ad hoc packages. The job runs `.github/scripts/sign-macos.sh` with Apple's tools only.

To build signed packages without a release, with a test that 0.10.0 updates itself to them and
that the signed app refuses an ad hoc update:

```bash
gh workflow run package-macos.yml --ref main -f signed=true
```

The secrets are in the environment `macos-signing` (repository Settings > Environments):

- Required reviewer: Mehran, with "Prevent self-review" off, since nobody else can approve.
- Deployment branches and tags: the branch `main` and the tag pattern `v*`, nothing else.

| Name | Kind | Holds |
|------|------|-------|
| `MACOS_CERTIFICATE_P12` | Secret | The Developer ID Application certificate with its private key, as base64 of the `.p12` |
| `MACOS_CERTIFICATE_PASSWORD` | Secret | The password the `.p12` was exported with |
| `NOTARY_KEY` | Secret | The text of the App Store Connect API key's `.p8` file |
| `NOTARY_KEY_ID` | Secret | That key's ID |
| `NOTARY_ISSUER_ID` | Secret | The issuer ID shown above the team keys |
| `APPLE_TEAM_ID` | Variable | The 10-character team ID, which the finished files are checked against |

**The certificate.** Only the Account Holder can create one. In Keychain Access, Certificate
Assistant > Request a Certificate From a Certificate Authority, saved to disk. At
[Certificates](https://developer.apple.com/account/resources/certificates/list), add a Developer
ID Application certificate with **G2 Sub-CA**; the older authority expires on 2027-02-01. Open the
downloaded file, then export the certificate together with its key from My Certificates as a
`.p12`. Keep a copy of that file and its password outside this Mac and GitHub. Then:

```bash
base64 -i DeveloperID.p12 | gh secret set MACOS_CERTIFICATE_P12 --env macos-signing --repo meh7an/allot
gh secret set MACOS_CERTIFICATE_PASSWORD --env macos-signing --repo meh7an/allot
```

**The notary key.** In App Store Connect, Users and Access > Integrations > App Store Connect
API, a **team** key: Apple does not let an individual key use the notary service. Start with the
Developer role. The `.p8` downloads once.

```bash
gh secret set NOTARY_KEY --env macos-signing --repo meh7an/allot < AuthKey.p8
gh secret set NOTARY_KEY_ID --env macos-signing --repo meh7an/allot
gh secret set NOTARY_ISSUER_ID --env macos-signing --repo meh7an/allot
gh variable set APPLE_TEAM_ID --env macos-signing --repo meh7an/allot
```

**Renewing.** A G2 certificate lasts one year. Make the next one some weeks before it ends (up to
five can exist side by side), replace the two certificate secrets, and check them with the hand
run above. The API key has no end date; to replace it, create the new one, set its three secrets,
run the check, then revoke the old one.

| What happened | Effect |
|---------------|--------|
| The certificate expired | Released versions keep installing, opening and updating, since a timestamp proves they were signed in time. Nothing new can be signed until it is renewed. |
| The membership lapsed | The same, and no new certificate until it is renewed. |
| The certificate was revoked | Every version signed with it stops opening, installed ones too. Ask for this only when its key has leaked: Apple takes the request at product-security@apple.com. Then sign and publish a new release at once; users have to install it from the DMG. |
| The API key leaked | It can submit files in the team's name but not sign them. Revoke it in App Store Connect and create another. |
| Releases move to another team | Signed apps refuse the new team's updates, so their users have to install one version by hand. |

Once a signed release is out, every later one has to be signed by the same team: installed signed
apps refuse anything else.

| The `sign` job stops with | Do |
|---------------------------|----|
| "... is not set" | The environment lacks that secret or variable, or the job ran without the environment. |
| "must hold one valid Developer ID Application certificate" | The `.p12` was exported without its key, holds another kind of certificate or several, or the certificate expired. |
| "Apple did not notarize the ...: Invalid" | Read the log printed above it; it names each file and what is wrong with it. |
| "Apple did not notarize the ...: In Progress", or no status | Apple took longer than 45 minutes. Re-run the failed job. |
| "took no submission" | The key, its ID or the issuer is wrong, its role is too low, or an agreement waits to be accepted at developer.apple.com. |

### Re-running a channel

Each channel fails alone, so Re-run failed jobs on the run's page finishes a release. Running a
channel again is safe: the tap is only pushed when it differs and never moves to an older version,
winget gets no pull request for a version it already has or one with a pull request open, npm
skips each package whose version is already published, crates.io skips each crate whose version
it already has, the AUR is only pushed when the recipe differs and never moves to an older
version, the MCP Registry skips a version it already lists, and the issue is opened once per tag. A prerelease goes to no channel.

A re-run uses the workflow at the tag. To get a later fix to `distribute.yml`, or for a tag that
predates the file (v0.3.0 and older, which publishing could not start), run `main`'s copy by hand:

```bash
gh workflow run distribute.yml -f tag=v0.5.0 -f channel=homebrew
```

The `npm` job packs from the commit the workflow runs at, so a hand run also takes a fix to
`npm/pack.mjs` on `main` (as v0.10.0's did).

### Checking a release

What each channel serves, without installing anything (a new npm version can take a minute to
show):

```bash
npm view @meh7an/allot dist-tags.latest
cargo search allot-cli --limit 1
curl -s https://raw.githubusercontent.com/meh7an/homebrew-allot/main/Formula/allot.rb | grep -m1 url
curl -s https://raw.githubusercontent.com/meh7an/homebrew-allot/main/Casks/allot-app.rb | grep -m1 version
curl -s "https://registry.modelcontextprotocol.io/v0/servers?search=io.github.Meh7an/allot" | grep -o '"version":"[^"]*"'
```

The CI run after publishing installs the new release with both install scripts on every OS, into
throwaway homes (`install-scripts` jobs). On a real machine, `allot update` (or Update in the tray
or Allot.app) takes an install to it. npm and cargo can install into a throwaway folder beside a
real setup: `npm i -g --prefix <dir> @meh7an/allot@<version>`, `cargo install --locked --root
<dir> allot-cli allotd allot-mcp`. Windows Sandbox on Windows 11 build 26300 enforces code
integrity and blocks every unsigned binary, Allot's included, so it cannot check the Windows
packages.

### The tap's deploy key

The key never expires. To create it or replace it, with the old one then removed from the tap's
settings:

```bash
ssh-keygen -t ed25519 -N "" -C "allot distribute" -f tap-key
gh repo deploy-key add tap-key.pub --repo meh7an/homebrew-allot --allow-write --title "allot distribute"
gh secret set TAP_DEPLOY_KEY --repo meh7an/allot < tap-key
rm tap-key tap-key.pub
```

To prove the key and the job without a release, push a fake version to a throwaway branch of the
tap, read its diff, and delete the branch. The job refuses a fake version on the tap's `main`.

```bash
gh workflow run distribute.yml -f tag=v0.5.0 -f channel=homebrew -f test_version=0.99.0 -f tap_branch=test/fake-version
```

### The winget token

The `winget` job runs [Komac](https://github.com/russellbanks/Komac), which writes the new
version's manifests from the last one merged in `microsoft/winget-pkgs` and opens the pull
request from the fork `meh7an/winget-pkgs`. The first version, 0.3.0, went in by hand. The pull
request is merged by winget's moderators after its checks pass; one that the bot hands back for
changes closes itself after 8 days without an answer.

Komac cannot open the pull request with a fine-grained token, so `WINGET_TOKEN` is a classic
token (Settings, Developer settings, Personal access tokens, Tokens (classic)) with `public_repo`,
which `komac sync-fork` also needs `workflow` beside. It can write to every public repository of
`meh7an`, so give it an expiry and replace it before then:

```bash
gh secret set WINGET_TOKEN --repo meh7an/allot
```

To prove the token and the job without a pull request, print the manifests Komac would submit:

```bash
gh workflow run distribute.yml -f tag=v0.5.0 -f channel=winget -f winget_dry_run=true
```

### The npm packages

The `npm` job builds five packages from the release's archives, each checked against its
`.sha256`: `@meh7an/allot-win32-x64`, `-linux-x64`, `-linux-arm64` and `-darwin-arm64` with the
binaries (and the tray app on Windows), then `@meh7an/allot` with the launcher, which depends on
the four as optional dependencies. It publishes them in that order, by trusted publishing, so no
npm token is stored; npm adds provenance itself. Every run uploads the tarballs as the artifact
`npm-<tag>`.

npm only lets a package that exists take a trusted publisher, so the first version of each went
up by hand: 0.3.0, from a dry run's artifact. Publish the tarballs CI packed, not ones packed on
Windows, where the binaries would lose their executable bit:

```bash
gh workflow run distribute.yml -f tag=v0.3.0 -f channel=npm -f npm_dry_run=true
gh run download <run id> --repo meh7an/allot --name npm-v0.3.0 --dir npm-v0.3.0
npm login
while read -r name tarball <&3; do
  npm publish "npm-v0.3.0/$tarball" --access public
done 3< npm-v0.3.0/packages.txt
```

Then give each of the five packages its trusted publisher, with 2FA on the account and npm
11.15.0 or newer. A new one expires unless a publish uses it within 2 days, so do this right
before publishing the next release:

```bash
while read -r name tarball <&3; do
  npm trust github "$name" --file distribute.yml --repo Meh7an/Allot --allow-publish
done 3< npm-v0.3.0/packages.txt
```

npm compares the repository with the one in the run's OIDC token, case and all, and GitHub
gives it as `Meh7an/Allot` (it gave `meh7an/allot` until v0.6.0). So write it in that case in
two places: the trust setting, and `REPOSITORY` in `npm/pack.mjs`, which becomes each
package's `repository.url`. A trust setting in the wrong case fails the publish with
`ENEEDAUTH`; a `repository.url` in the wrong case fails it with E422 "repository.url ... expected
to match ... from provenance". `npm trust list <package>` shows a package's settings, and adding
one it already has answers 409 Conflict.

Once a release has gone through, Settings, Publishing access, "Require two-factor authentication
and disallow tokens" on each package leaves trusted publishing as the only way in.

### The crates

The `crates` job publishes `allot-shared`, `allot-core`, `allot-client`, `allot-sampler`,
`allot-updater`, `allot-cli`, `allot-mcp` and `allotd` from the tag, in one `cargo publish`, with a
token crates.io issues for that run alone. A published crate name and version can never be deleted; a yank only
keeps new projects from picking a version. To package and build them without publishing:

```bash
gh workflow run distribute.yml -f tag=v0.5.0 -f channel=crates -f crates_dry_run=true
```

A crate takes a trusted publisher only once it exists, so each one's first version went up by
hand, with a token from crates.io's Account Settings (`publish-new` and `publish-update`, crates
matching `allot*`, with an expiry). crates.io allows five new crates at once and then one per ten
minutes, so the eight go in four steps:

```bash
cargo login
cargo publish --locked -p allot-shared -p allot-core -p allot-client -p allot-sampler -p allot-updater
# ten minutes later
cargo publish --locked -p allot-cli
# ten minutes later
cargo publish --locked -p allot-mcp
# ten minutes later
cargo publish --locked -p allotd
```

Then, on each crate's Settings, Trusted Publishing, add GitHub with owner `meh7an`, repository
`allot`, workflow `distribute.yml` and no environment, and revoke the token.

`allot-updater` came later: its first version, 0.7.0, went up by hand on its own, and its trusted
publisher was only added at 0.10.0. Until then every release published the crates before it and
stopped there with 403 "token is not valid for crate". A crate added to the workspace later needs
the same: its first version by hand, from the commit its tag will point at, then its trusted
publisher, before the release that would publish it. crates.io compares the owner and repository
without case, so `meh7an`/`allot` keeps working.

### The AUR package

The `aur` job writes `packaging/aur` (the `PKGBUILD`, its `allot-bin.install` messages and the
0BSD `LICENSE` for the recipe) into a clone of the AUR's `allot-bin`, with the tag's version and
the two Linux tarballs' checksums from their `.sha256` files. In an Arch container it writes
`.SRCINFO`, builds the package with makepkg, runs namcap, installs it with pacman and runs each
binary, then pushes to the AUR's `master` as Mehran, over SSH, after checking the AUR's Ed25519
host key against the fingerprint on its home page. A change to `packaging/aur` reaches the AUR
with the next release, or with a hand run for the current tag, which gives it the next `pkgrel`.

The AUR's plain `allot` is another project's, and both install `/usr/bin/allot`, so `allot-bin`
conflicts with it and does not claim to provide it.

Before the first push, on the AUR account (aur.archlinux.org, My Account), add the public half of
a key made for this job alone:

```bash
ssh-keygen -t ed25519 -N "" -C "allot distribute" -f aur-key
gh secret set AUR_SSH_KEY --repo meh7an/allot < aur-key
rm aur-key
```

Paste `aur-key.pub` into the account's SSH Public Key field, then delete it. The key can write to
every package of the account. The first push creates the package. To build it and print what
would be pushed, with no key:

```bash
gh workflow run distribute.yml -f tag=v0.9.0 -f channel=aur -f aur_dry_run=true
```

### The MCP Registry listing

The `mcp-registry` job publishes the root `server.json` to the official MCP Registry
(registry.modelcontextprotocol.io) with the tag's version, after `mcp-publisher validate`. It
logs in with GitHub OIDC, which allows only names under `io.github.Meh7an/`, in the exact case
GitHub gives the owner. The listing has no package and no remote, only a `websiteUrl` to the
install guide, so nothing installs the server without `allot install`. The job pins
mcp-publisher's version and the SHA-256 of its Linux archive, from the release's checksums file.

A version is final once listed: its text cannot change, and there is no unpublish. To hide one,
log in with `mcp-publisher login github` and run
`mcp-publisher status --status deprecated --message "<why>" io.github.Meh7an/allot <version>`
(or `--status deleted`). To validate and log in without publishing:

```bash
gh workflow run distribute.yml -f tag=v0.9.2 -f channel=mcp-registry -f mcp_registry_dry_run=true
```

### The KDE Store listing

The KDE widget is listed on store.kde.org in Plasma 6 Monitoring, which Get New Widgets
shows. The store has no upload API, so each release's `Manual stores` issue lists the
`.plasmoid`, its checksum and the steps: add it under the listing's Files with the release's
version, delete the older file, and set the listing's Version.

Get New Widgets installs into the same folder as `allot install`
(`~/.local/share/plasma/plasmoids/tech.mehran.allot`), through the same KPackage upgrade as
`kpackagetool6 -u`, so there is only ever one copy. It replaces the files only when the new
`KPlugin.Version` is higher, and either way records the widget in
`~/.local/share/knewstuff3/plasmoids.knsregistry`. From then on `allot update` leaves the widget
to the store, and the store offers an update whenever the listing's version changes. To hand
the widget back to `allot update`, remove it in Get New Widgets and install the release's
`.plasmoid` with `kpackagetool6 -t Plasma/Applet -i`.
