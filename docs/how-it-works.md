# How Allot works

The parts, what the daemon does with a request, and where each platform differs. For running it
day to day, see the [runbook](runbook.md).

```mermaid
flowchart LR
    subgraph session["Each Claude Code session"]
        skill["resource-guard skill"]
        mcp["allot-mcp<br/>(MCP server)"]
        hook["allot hook pre-tool / post-tool / prompt<br/>(hooks)"]
    end
    panel["Panel<br/>(tray, menu bar, GNOME, KDE)"]
    allotd["allotd daemon<br/>127.0.0.1 + token"]
    db[("SQLite<br/>leases, history")]
    os["OS counters<br/>(see Platform support)"]

    skill -- "acquire_lease / release_lease" --> mcp
    mcp -- "HTTP + heartbeat" --> allotd
    hook -- "covering lease? bind the call, notices" --> allotd
    panel -- "state, kill, remove, settings<br/>(GNOME over D-Bus)" --> allotd
    allotd --- db
    os -- "samples every second" --> allotd
```

## The parts

| Part | What it does |
|------|--------------|
| `allotd` | The daemon: samples the machine every second, keeps the lease ledger in SQLite, and serves an HTTP API on `127.0.0.1` with a bearer token; on Linux also a D-Bus interface on the session bus (`tech.mehran.Allot`), which the GNOME extension uses. No window; it logs to a file. Once a day it asks github.com whether a newer release exists (the `update.check` setting turns that off) and starts `allot update` when a panel asks; see the runbook's [Updates](runbook.md#updates). |
| `allot-mcp` | The MCP server each session starts (`allot`): `system_snapshot`, `can_fit`, `acquire_lease`, `release_lease`, `list_leases`, `answer_resize`. It heartbeats its leases and releases them when the session ends. |
| `allot hook pre-tool` | A PreToolUse hook for the Bash and PowerShell tools. It denies a heavy command when the session holds no covering lease, and lets it through with a warning when allotd is down. With `hook.automatic_leases` on it takes the lease itself instead (see Automatic leases below). While the session holds an active lease it ties every call to it, heavy or not, so the lease lasts as long as the command runs. |
| `allot hook post-tool` | A PostToolUse and PostToolUseFailure hook that tells the session, once, when you stopped its job or removed its request, or when it kept the machine busy with no lease, and tells allotd that the call ended. |
| `allot hook prompt` | A UserPromptSubmit hook that tells the session the same notices with its next turn, such as the one a finished background command starts. The same subcommand answers the PostToolBatch, PermissionDenied, Stop, SubagentStop and Interrupt hooks, which tell allotd that a command never started or that a turn is over; with automatic leases off it does nothing for them. |
| `allot-tray` | The Windows tray app: an icon that shows how busy the machine is, and a flyout with every session's jobs, Kill and Remove, resource meters, and notifications. Only a client of allotd. |
| Menu bar app, GNOME extension, KDE widget | The same for macOS and Linux desktops, also only clients of allotd. |
| `resource-guard` skill | Tells Claude when and how to lease. A CLAUDE.md rule points sessions to it. |
| `allot` | The CLI: status, leases, history, kill, remove, resize answers and pins, daemon control, install, and `allot guard`, which runs a script's launch only under an active lease of its session. |

## What the daemon does with a request

- **Admission.** A lease is granted when its profile fits in what the machine has free, keeping
  a headroom (15% by default). Each session that holds leases counts at the larger of what they
  reserve and what it uses, so a job that runs hotter than it reserved holds back new grants.
  When not all the cores a lease asks for are free, it starts on the free cores, down to a
  minimum, and its RAM shrinks the same way when the request, class or preset names a minimum
  for it. GPU and VRAM are all or nothing. Otherwise it queues; smaller jobs may backfill ahead
  of a queued one only when that does not delay it, so nothing starves.
- **Resizing.** A long run is checked after 5 minutes, then every 2. One that settles well
  below its reserved cores is lowered to what it uses plus a margin, never below its minimum,
  and queued jobs start in the room it gave back; one that then needs more grows back, up to
  what it asked for, into room free now. A run that started on less RAM than it asked for
  grows back when the memory it holds goes above its grant; allotd never lowers a running
  lease's RAM by itself. The session and the panels are told, and the user or the session can ask
  for more, keep the old size for the run, or pin the job's size.
- **Learned profiles.** Every released lease records what the job really used. The next run
  of the same command in the same folder is estimated from that history, not only from what
  the session declared: it reserves more when earlier runs needed more, and after 3 runs it
  reserves less when they used less (what they used plus 10%). `allot history` shows the
  median, p90 and max of each job.
- **Benchmarks.** A `benchmark_exclusive` lease drains the machine and waits for it to stay
  quiet before it is granted, so measurements are not disturbed. The background noise during
  the run is recorded on release.
- **Liveness.** Leases are kept alive by heartbeats and tied to the session's process. A
  session that ends or crashes loses its leases within a second or two, so they never leak.
- **Bound commands.** Each command run under a lease is bound to it: the process the call
  started, or an `allot guard`'s own process. The lease stays active while any of them runs,
  and ends by itself once none does and the session has been idle for 3 minutes, for sessions
  that forget to release.
- **Automatic leases.** With `hook.automatic_leases` on, the PreToolUse hook asks allotd for a
  `normal` lease for the heavy command in front of it, tied to that one tool call. It waits up to
  `hook.wait_secs` for room; if there is none it blocks the command and leaves the queued request
  to Claude, which waits for it and runs the command again, and that run takes the lease over.
  There are no heartbeats and nobody releases the lease: the hooks tell allotd when the call ended,
  went to the background or never started, and allotd watches the command's process only for a
  background command or one no hook reported on. Benchmarks, custom sizes and scripts the rules do
  not recognize stay explicit leases. Claude learns the setting is on from the MCP server's
  instructions. The runbook's [Automatic leases](runbook.md#automatic-leases) section has the rest.
- **Counting a session.** A session's load is its processes, including what a command moved
  out of the process tree: on Windows each Claude Code process runs in a job object its
  children cannot leave; on Linux and macOS a call's Unix session ID, plus the lease's scope on
  Linux. Work in containers, WSL, services or scheduled tasks is counted as background, and the
  session's measurement is marked incomplete while such a command runs.
- **Work with no lease.** A session that keeps 2 or more cores busy for a minute with no
  active lease is told so once through its hooks, and the panels show it on a No lease line.
- **Fail-open.** If allotd is down, the hook lets commands run with a warning instead of
  blocking every shell call.

The runbook's [Admission](runbook.md#admission) section has the rules, the defaults and how to
read a queued lease's reasons.

The classes are `light`, `cpu_heavy`, `gpu_heavy`, and `mixed`; timing work adds the lease
kind `benchmark_exclusive`. `allot classes` prints the class profiles and the rules that decide
which commands count as heavy.

## The panel

The Windows tray app, the macOS menu bar app, the GNOME extension, and the KDE widget all show the
same things. The icon shows whether the machine is idle, busy, or has jobs waiting. Click it to
open the panel:

- **Jobs.** Each running or queued job with its process, command, class, time, and estimate;
  a bar fills toward the estimate. Finished and stopped jobs stay for a moment with how they
  ended.
- **Kill** (running jobs) and **Remove** (queued ones) ask once more (Kill?) before they act.
  Kill ends only the process trees the lease's commands started, and what they moved out of
  them: never Claude Code itself, allotd, allot, allot-mcp, or a process older than the
  command. The lease ends and its session is
  told that you stopped the job, so Claude says so and asks you whether to retry or skip; it
  never retries on its own.
- **Benchmarks** show their phase: draining the machine, waiting for quiet, running alone.
- **Resources** shows CPU, RAM, GPU, VRAM, and drives, with what is used, reserved by leases,
  and free; Settings picks the meters.
- **No lease** lists the sessions that keep the machine busy with no active lease, with how
  many cores and which process when you point at it. A warning mark on a running job's strip
  says its measurement may miss load.
- **Notifications** for a stopped service, a job running well past its estimate, finished jobs,
  jobs stopped from outside the panel, and work with no lease (off by default); each can be
  turned on or off in Settings.
- **Pin** keeps the panel up.
- **Settings** (More options) edits every setting of allotd and of the panel; see the runbook's
  [Settings window](runbook.md#the-settings-window).
- **Stop service** stops allotd until you start it again, from a panel, `allot daemon start`,
  or your next sign-in. Sessions do not start it meanwhile, and run heavy commands without leases.

On Windows, **Stay open** keeps the flyout up too and a pinned flyout can be dragged. The flyout
opens next to the tray icon on whichever edge the taskbar is. The tray menu opens Settings, starts
or stops allotd, and turns Launch at logon on or off, as the Panel page of Settings does (it is
also listed in Task Manager's Startup apps as Allot).

## Files

All under `%USERPROFILE%\.allot\`, or `~/.allot` on Linux and macOS, which have no `bin/tray/` and
keep the panel's settings in `tray.json` too. On Windows it is not under `AppData` because the
Claude desktop app is MSIX-packaged and Windows redirects its writes to `AppData` into a folder that
terminal sessions cannot see.

| Path | Contents |
|------|----------|
| `bin\` | `allot.exe`, `allotd.exe`, `allot-mcp.exe` |
| `bin\tray\` | The tray app, `allot-tray.exe` and its runtime. |
| `config.toml` | Optional overrides of the defaults. allotd reloads it within 5 s. |
| `allot.db` | Leases, their audit trail, and job history (SQLite, WAL). |
| `token` | The bearer token clients send to allotd. |
| `tray.json` | The panel's settings: meters, notifications, first run. |
| `logs\allotd.log` | The daemon log, rotated at 10 MB, five files kept. |
| `logs\tray.log` | The tray app's log. |

In `~/.claude/`, the install writes `skills/resource-guard/SKILL.md` and `allot.md`
(the rule CLAUDE.md imports), and adds its entries to `settings.json` and `CLAUDE.md`.

## Platform support

Windows 10 and 11 on x86_64: the sampler reads Windows performance counters (PDH) and DXGI for
vendor-neutral GPU and VRAM usage, autostart uses a Windows logon task and the Run key, and the
tray app is a WinUI 3 app. GPU numbers cover one adapter.

Linux on x86_64 and aarch64 with glibc 2.35 or newer: the sampler reads `/proc` and sysfs, and
NVML or DRM for the GPU, autostart is a systemd user unit, and jobs run in cgroup v2 scopes where
systemd allows it. The panel is a GNOME Shell extension or a KDE Plasma 6 widget.

macOS 14 or newer on Apple Silicon: the sampler reads the Mach VM statistics and memory pressure
level, and IOKit for the GPU and drives (per-process GPU figures are estimates), autostart is a
LaunchAgent, and the panel is a menu bar app, with Liquid Glass on macOS 26 and newer and a
standard look on 14 and 15. Memory is shared with the GPU, so video memory counts against RAM.
Releases from 0.11.0 on are signed with a Developer ID and notarized. Older ones, and builds from
source, are signed ad hoc.
