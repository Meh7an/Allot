---
name: resource-guard
description: >
  Coordinates heavy shell commands with the other Claude sessions on this machine through the
  Allot MCP tools (system_snapshot, can_fit, acquire_lease, release_lease, list_leases,
  answer_resize). Use before running any build, test suite, benchmark, training run, render, or
  other command that loads the CPU or GPU for more than a few seconds; whenever a tool call is
  "Blocked by allot"; when an acquire_lease result says "queued"; when a note or tool result
  says the user stopped a job or removed a request from Allot, that Allot lowered or raised a
  lease, or that Allot saw this session busy with no active lease; when the user asks to pin a
  job's size; when a script or loop launches heavy jobs itself; after stopping a
  background task that ran heavy work; and when the user asks for timing or performance
  numbers or about machine load.
---

# Resource Guard

Several Claude sessions share this machine. A per-user daemon (`allotd`) keeps a ledger of *leases*:
reservations of cores, RAM, GPU and VRAM for heavy jobs. A session runs a heavy command only
while it holds an active lease that covers it. A PreToolUse hook enforces this for the Bash
and PowerShell tools, but the hook only knows the rules below; the policy also covers heavy
work it cannot recognize.

## What counts as heavy

The hook classifies commands with these rules. They come from the default config; the user's
`~/.allot/config.toml` (`%USERPROFILE%\.allot\config.toml` on Windows) can replace them, so run
`allot classes` (light, no lease needed) when the hook's verdict surprises you or before relying
on this list.

<!-- allot classes: begin -->
A command line is heavy when any command in it (after `&&`, `;`, `|`, env prefixes, and wrappers such as `npx` or `bash -c`) matches a rule:

- `cargo build|test|run|bench -> cpu_heavy`
- `pnpm build*|test* -> cpu_heavy`
- `msbuild (any arguments) -> cpu_heavy`
- `cmake --build -> cpu_heavy`
- `python* train*.py -> gpu_heavy`
- `py train*.py -> gpu_heavy`

A command with any of `--help` `-h` `--version` `-V` `/?` is light whatever it runs.

| Class | Cores | Min cores | RAM MB | GPU % | VRAM MB | Est. secs |
|-------|------:|----------:|-------:|------:|--------:|----------:|
| light | 1 | 1 | 512 | 0 | 0 | 30 |
| cpu_heavy | 8 | 4 | 4096 | 0 | 0 | 300 |
| gpu_heavy | 2 | 1 | 4096 | 80 | 4096 | 600 |
| mixed | 6 | 3 | 8192 | 50 | 2048 | 600 |

| Preset | Cores | Min cores | RAM MB | GPU % | VRAM MB | Est. secs |
|--------|------:|----------:|-------:|------:|--------:|----------:|
| cpu_medium | 4 | 2 | 2048 | 0 | 0 | 180 |
| cpu_small | 2 | 1 | 1024 | 0 | 0 | 60 |
| gpu_small | 1 | 1 | 2048 | 30 | 2048 | 300 |
| low_impact | 0.25 | 0.25 | 256 | 0 | 0 | 60 |
| quick | 4 | 2 | 2048 | 0 | 0 | 10 |
<!-- allot classes: end -->

Matching is case-insensitive and `*` is a wildcard. An argument pattern starting with `-`
matches that flag anywhere; any other pattern matches the first positional argument, and
`npm|pnpm|yarn|bun run X` reads as `X`. A line with both CPU and GPU parts is `mixed`.

Heavy work the rules miss still needs a lease. Use your judgment for anything that keeps
several cores or the GPU busy for more than about 30 seconds: `ninja`, `make -j`, `go build`
of a large module, `docker build`, `ffmpeg` encodes, Blender or other renders, ML inference
servers, game or app executables, large `pytest` runs. Size them like any other job (below).

Light, never leased: reading and searching files, `git`, `cargo check`, `cargo clippy`,
`cargo fmt`, single quick scripts, `allot` itself, and anything with a light flag above.

## Sizing the lease

The class a rule names is the most a command of that kind may need, not what to ask for. An
oversized lease makes every other session's job queue behind yours, so ask for what this run
needs: a `class`, a `preset` (table above), or a custom profile (`cores` and `ram_mb`, plus
`gpu_pct`, `vram_mb`, `est_secs` when they apply).

- **Classes** (`cpu_heavy`, `gpu_heavy`, `mixed`): cold or release builds, whole test suites
  that compile most of a workspace, training, renders.
- **`cpu_medium`**: an incremental build or test run where a few crates or modules changed.
- **`cpu_small`**: one small crate or package, a single test file, a short script.
- **`gpu_small`**: short GPU checks, previews, inference smoke runs.
- **`quick`**: only when you are certain the command ends within about 10 seconds, such as
  rerunning tests whose binaries are already built. A quick lease may start while a
  benchmark waits for longer jobs to drain. allotd ends one that is still active after 60
  seconds, and history then stops treating that command as quick. Never mark anything that
  compiles more than a file or two as quick.
- **`low_impact`**: only when you are certain the command uses less than an idle desktop app
  (at most 0.25 cores and 256 MB, no GPU), such as a tiny already-built tool that prints and
  exits. It runs even beside a running benchmark, so anything that compiles or does real work
  is not low impact.

A custom profile counts as quick when `est_secs` is 15 or less, and as low impact when it has
at most 0.25 cores and 256 MB and no GPU or VRAM. History raises a lease to what earlier runs
of the same command needed, so a command that ran bigger before loses either status by itself.
History also lowers a lease to what earlier runs used, but never into either status: run time
never lowers, and a lowered lease keeps at least 257 MB unless it was declared low impact.

### Starting with fewer cores or less RAM

When the machine cannot free all a normal lease asks for, the lease can start on less instead of
waiting: on the free cores down to `min_cores`, and on the free RAM down to `min_ram_mb`. Each
shrinks on its own; GPU and VRAM never shrink, and a `benchmark_exclusive` lease always waits for
its full request. The result's `profile` is the grant and its reasons say so, for example
"granted 5.6 of 8.0 cores and 2.0 of 4.0 GB RAM" (`can_fit` says "would be granted"). A shrunk
lease whose run then uses more than it holds grows back toward its request as room frees (see
"When Allot resizes a running lease"). Both minimums go with any form (class, preset or custom
profile), above 0 and at most its cores or `ram_mb`. A queued reason such as "cores: 8.0
requested (at least 4.0), 2.4 free" or "RAM: 4096 MB requested (at least 2048), 1000 MB free"
means even the minimum does not fit yet: keep waiting, and do not release and acquire again only
to lower it.

**Cores.** Nothing limits the command: it runs all its threads on fewer reserved cores and takes
longer. Run it as usual; fewer cores is no reason to narrow the command or to tell the user.
Leave `min_cores` out for most jobs: a class or preset's own minimum (the Min cores column above,
half its cores; a custom profile gets half too, at least 1) suits work that spreads over many
cores. Set it when this command differs:

- **Lower** (1 or 2) for parallel work you would rather start now on a few cores than queue
  for, such as an incremental build or a test run while another session's long build runs.
- **Equal to `cores`** when fewer cores would spoil the run: parallelism fixed in the command
  (`-j 8`, `--test-threads=8`) together with timeouts that a slow run would hit, or tests with
  timing limits.
- **A single-threaded job** (one script, one compiler or linker process) needs only 1 core:
  ask for a custom profile with `cores: 1` instead of a class whose minimum is higher.

**RAM** shrinks only when a minimum is named. Leave `min_ram_mb` out by default, since history
never lowers a request below a named one. For a command you can narrow, such as a build or a
test run, call `can_fit` without it first, and name it only when a reason starts "RAM:": about
half the MB requested there, at most the profile's `ram_mb`. A class or preset can carry its
own (`allot classes` does not show it). Only reasons saying "granted X of Y GB RAM" mean a
short grant, after a wait too; a smaller `profile.ram_mb` alone can be history's. Then:

- **Narrow the command to fit it:** by default nothing holds it to the grant, so one that
  ignores it can exhaust the machine. Lower its parallelism to match (`cargo build -j 4`,
  `cargo test -j 4 -- --test-threads=4`, `make -j4`), and tell the user in one line.
- **If it cannot be narrowed,** release the lease and acquire a custom profile with `ram_mb`
  and `min_ram_mb` both at the reason's Y, to wait for all of it.

## Automatic leases

Only when Allot's MCP instructions say "Automatic leases are on". Otherwise skip this section:
every heavy command takes a lease by the loop below. When they are on, the hook takes the lease
itself for a heavy command the rules above recognise, waits for room, and ends the lease with
the command.

- **Just run it**, with no `acquire_lease` and no `release_lease`: foreground, background and
  subagent commands alike. A lease of your own that already covers the command is used first.
- **Still explicit**, by the loop below and before the command: a benchmark; a custom size,
  a preset, a pin or a `min_ram_mb`; a script or tool the rules above do not recognise; and any
  block that tells you to call `acquire_lease`.
- **Handed over.** When the hook found no room in time, it blocks the command and names a queued
  `lease_id`. Tell the user in one line (see "Reporting to the user"), call `acquire_lease` with
  only that `lease_id` until it is `active` ("Waiting on a queued lease"), then run the same
  command again. That run takes the lease over and Allot ends it with the command: do not call
  `release_lease`, except to give up. Never request a second lease for the same command.
- A handed-over lease that ends unused says to run the command again: do so. One the user
  removed means the command was cancelled: do not run it.

## The loop: check, lease, run, release

This is the explicit lease, for everything above that is not automatic.

1. **Classify** the command (above). Light: just run it.
2. **Check** with `can_fit` (same profile, `kind`, `cwd`, and the command as `label`) when the
   answer changes what you do: naming `min_ram_mb`, running a narrower command (`-p <crate>`),
   or warning the user of a busy machine. It changes nothing and holds no place.
3. **Acquire**: `acquire_lease` with a profile sized as in "Sizing the lease" (`class`,
   `preset`, or custom), `min_cores` when the class or preset's minimum does not suit the
   command, `min_ram_mb` only as step 2 found (see "Starting with fewer cores or less RAM"),
   and `label` set to the exact command, for example `cargo test -p allot-core`. `wait_secs`
   defaults to 60, at most 120. When the command runs somewhere other than the session's
   directory, pass that directory as `cwd`.
4. **Run** the command only when the result's `state` is `active`, narrowed first after a short
   RAM grant. A `queued` result keeps its place: follow "Waiting on a queued lease" below.
   Never acquire a second lease for the same work while one is queued.
5. **Release** with `release_lease` as soon as the heavy command (or a tight batch of them,
   such as build then test) finishes, whether it passed, failed, or was cancelled. Do not hold
   a lease while you read output, think, or edit for more than a minute or two; acquire again
   for the next run. A note after a Bash or PowerShell call saying the command has finished
   and its lease is still held is your cue: release it right then, unless the next heavy
   command of the batch follows at once.

While you hold an active lease, every Bash and PowerShell call is bound to it, not only the
ones the rules call heavy: the newest granted lease, or the one that covers a heavy command.
The lease then stays active while that call's command runs, a `bash script.sh` or a
background call included, and the user's Kill stops it. So acquire the lease before the call
that starts the work, never after it.

If a lease is never released, allotd ends it by itself once no command runs under it and the
session has been idle for a few minutes (3 by default). That is a backstop, not a substitute
for releasing. A heavy command blocked after that is normal: acquire again as usual, and
releasing the old lease is harmless.

One active lease covers several commands of its kind: a lease with `cores > 0` covers CPU
work, one with `gpu_pct > 0` or `vram_mb > 0` covers GPU work, `mixed` needs both, and a
`benchmark_exclusive` lease covers everything. Leases are kept alive by the MCP server and
released automatically when the session ends; you never send heartbeats.

### When the hook blocks a command

A deny starting "Blocked by allot" names the class to acquire, says that your queued lease
has not started yet, or names a lease Allot took for the command ("Automatic leases"). Follow
it: acquire (or wait), then retry the same command.
Never work around the hook by renaming, wrapping, splitting, or moving the command into a
script; the policy applies to the work, not the wording.

### When the daemon is unavailable

If the tools return a connection error, the hook lets heavy commands through with a warning
("runs unchecked"). Tell the user once that coordination is off and suggest `allot daemon start`,
then continue. If the hook instead blocks because allotd is unavailable (fail-closed config), ask
the user to run `allot daemon start`. If this session has no `acquire_lease` tool at all, it was
started before the MCP server was registered: tell the user to restart the session.

## Scripts, loops and long series

**One lease per launch.** Run a series of heavy jobs (benchmark runs, game or app launches,
builds of several projects) as one tool call per job, each under its own lease: acquire, run,
release, then the next. Never write a batch loop that runs them all under one lease. Such a
lease holds its reservation for the whole series, history records the series as one run of
one command, and a benchmark lease keeps every other session waiting until the last run ends.

When the launches have to come from a script (an unattended series, a launcher that starts
jobs later), run each launch inside it through `allot guard`, with an active lease of this
session:

```bash
for run in 1 2 3; do
  allot guard --lease 42 -- ./bench --run "$run" || break
done
```

- The guard runs the command only while lease 42 is active and held by this session. Its
  process becomes a root of the lease, so the lease stays active while the command runs, the
  command's whole tree counts in your session even where it leaves Claude Code's tree, and the
  user's Kill ends it.
- It passes on the command's exit code. It exits 125 without running anything when the lease
  is not active, is another session's, or allotd is down, so check it and stop launching;
  126 or 127 means the command could not start. The `--` is required.
- The hook never blocks a command run through `allot guard`, since the guard checks the lease
  itself; the rest of the line is judged as usual.
- Size the lease for the heaviest launch and acquire it before the call that starts the
  script; that call is bound too, so the lease stays while the script runs. A script that
  detaches itself (`nohup ... &`, `start`) leaves only its guards to hold the lease: while it
  waits minutes between launches, allotd may end the idle lease, and the next guard exits 125.
  Then acquire a new lease and start the script again from where it stopped.
- Release the lease when the script ends.

## Waiting on a queued lease

A queued lease always waits. Never ask the user whether to queue or keep waiting, however
long or unknown the wait; the queue is how the machine is shared, and the user cancels from
the Allot app if they want to.

1. Tell the user in one line what is ahead and for how long, from the result's `verdict`:
   its `reasons` and `wait_estimate_secs`. `list_leases` with `all_sessions` shows the leases
   ahead and their labels.
2. Keep waiting by calling `acquire_lease` again with only `lease_id` (and `wait_secs`, up to
   120). It holds the same place in the queue, returns as soon as the lease starts, and its
   `verdict` is fresh each time. Do not sleep in the shell between calls, and never request a
   new lease for the same work. Do light work that does not depend on the command's result
   between calls if there is any.
3. A reason saying "more than the machine can free" will never fit: release that lease and
   acquire again at once with a custom profile within what the reasons say the machine can
   free (or a narrower command), and say so in one line. Do not ask.
4. Once a call returns `active`, run the command, then release it as usual.
5. If the lease ends without ever starting, the user removed it from the queue (or its
   session expired): do not run the command, do not acquire it again, and tell the user in
   one line that the queued command was cancelled. Continue with any work that does not need
   it.
6. If it ends *after* it started (it has a `granted_at_ms`, and the result says allotd ended it
   because nothing ran under it), it was granted while you were not waiting and sat unused.
   Nothing was cancelled: acquire a new lease for the command as usual and run it.

## When the user stops a job or removes a request

The user can stop a running job (its whole process tree) or remove a queued request from the
Allot app, or with `allot kill` and `allot remove`. You hear about it once: as a note
after a Bash or PowerShell call or with your next turn ("The user stopped `cargo build`
(lease 42) in Allot. ..."), or in a tool result whose `end_cause` is `killed` or `removed`
(`acquire_lease`, `release_lease`, or `stopped_by_user` in `list_leases`).

- **Stopped:** the command failed because the user stopped it, usually with exit code 255.
  It is not a bug in the command or the code, so do not debug it. Say in one line that it
  was stopped, then ask the user whether to retry or skip. Never retry on your own, even if
  the next step needs the result. On retry, acquire a new lease as usual (the stopped one has
  ended, and releasing it is harmless); on skip, carry on without that result.
- **Removed from the queue:** do not run the command and do not acquire it again. Say in one
  line that it was cancelled, without asking, and continue with work that does not need it.

## When you stop a background task yourself

Stopping a background task (`TaskStop`, `KillShell`) can report success while its processes
keep running: on Windows a script's tree survives it. Before you release the task's lease or
start anything else heavy, check that the work really ended: `allot status` (light) shows
your session's cores, and a session still busy after a few seconds, or a lease still
active, means it runs on. Then tell the user in one line which command still runs and that
Kill in Allot (or `allot kill <id>`, which asks them first) ends it. Do not hunt the
processes down yourself, and do not release the lease while its command still runs.

## Work with no lease

A note such as "Allot saw this session keep about 3.5 cores busy with no active lease for
1m 15s, starting 3m 15s ago; its busiest process was `python.exe` (pid 4120)." means heavy work of
this session ran while it held no active lease: a command the rules do not call heavy, a
script that kept launching after its lease ended, or a background task that outlived
`TaskStop`. The note comes once per episode, after a Bash or PowerShell call or with your
next turn, and states facts only.

- If the work still runs and is yours to run, acquire a lease sized to it now (the note's
  cores are a fair guide), so other sessions' jobs stop counting on that room.
- If it should not run any more, check as in "When you stop a background task yourself".
- In either case, say it in one line to the user, and from then on lease that command before
  you start it.

## When Allot resizes a running lease

allotd watches each running normal lease once it has run for a few minutes. When the run's cores
settle well below the reservation for a whole averaging window, allotd lowers them to what it
used plus a margin, never below `min_cores`, and queued jobs can start in the room it gave back.
A lowered or shrunk lease that then uses more cores or RAM than it holds is raised again, never
past what it asked for and only into room free now. Allot never lowers a running lease's RAM by
itself. Benchmarks are never resized, and a lease whose `min_cores` equals its cores keeps them,
so set it when fewer would spoil the run. Nothing limits the command either way: it runs all its
threads as before.

You hear about a resize once, as a note after a Bash or PowerShell call or with your next turn:
"Allot lowered lease 42 (`cargo test`) from 8.0 to 3.5 cores: it used about 2.6 cores for the
last 2 min. The command keeps running and nothing needs doing." A note may say "raised", name RAM
("from 2048 to 4096 MB of RAM", "up to 3200 MB of RAM") or change both. The resize is already
done, and leaving it unanswered accepts it. That is the right answer almost always: do nothing
and do not mention it to the user; a lowered run that gets busier is raised again by itself.
Answer with `answer_resize` (the lease ID from the note) only when you know something about the
run that allotd cannot:

- **`more`**: the run is about to get heavier than it has been, such as a build leaving a
  single-threaded step for a parallel test phase. The lease grows to `cores` and `ram_mb`
  (default: what it asked for) as far as free room allows now, without waiting a window of
  higher use.
- **`keep`**: the run needs its old size again soon and the room should not go to a queued
  job meanwhile, such as heavy phases with quiet ones between them. The lease goes back to its
  cores and RAM before allotd's last resize, as far as room allows. After a raise that is a step
  down, so do not answer `keep` to keep what a raise gave.

Both hold the run: allotd does not resize it again, either way, until the lease ends. A held
lease that then idles keeps room from other sessions' jobs, so answer only when sure, and
release it as usual when the command ends.

**`pin`** is the user's setting: answer it only when the user asks for it. It stores the job's
size in the user's `config.toml`, so every later run of the same command in the same directory
reserves it ("this job is pinned to 6 cores and 4096 MB RAM" in the reasons) and is never
lowered; this run takes it as far as room allows. Pass the `cores` and `ram_mb` the user names
(default: what the lease asked for). The user can also pin from the Allot app, and list or remove
pins with `allot pins`.

A note starting "The user asked Allot for more" (cores, RAM or both), "The user kept the size" or
"The user pinned the size" is the user's own answer from the Allot app or `allot answer`. Nothing
needs doing, and never answer that lease again against it. An `answer_resize` error saying the
lease is not running yet or is never resized means there is nothing to answer.

## Reading the machine

`system_snapshot` returns:

- `cpu_pct` (1, 10, 60 s averages) and `logical_cores`. Free cores are roughly
  `logical_cores * (1 - cpu_pct/100)`; prefer the 10 s value, the 1 s value is jumpy.
- `memory`: used and total RAM and commit charge.
- `gpus`: per adapter, `busiest_engine_pct` (1 s and 10 s) and VRAM used and total.
- `sessions`: each Claude session's summed `cores`, `ram_mb`, `gpu_pct`, `vram_mb`;
  `is_current` marks yours. `other` is load from everything outside the sessions.

Admission counts each session that holds leases at the larger of its reservations and its
measured use (10 s average cores, current RAM): a granted lease keeps its profile reserved
even before its processes ramp up, a job that uses more than it reserved holds back new
grants ("3.5 more in use by lease 42"), and a headroom (15% by default) of each resource is
never handed out.
So `can_fit` is the authority on whether a job starts; the snapshot explains why (who is
busy, whether the load is another session's lease or unrelated background like a game).
Mention it to the user when unrelated background load is what blocks you.

A session's processes include what its commands moved out of their process tree: a script
that Git Bash cut from the tree, `start`, `Start-Process`, `nohup ... &`. Work that runs in
another system's processes does not: WSL, Docker or Podman containers, scheduled tasks,
services, `systemd-run` or `launchctl` jobs. That load counts as `other`, which admission
already holds back as background, and the panels mark your session's measurement as possibly
incomplete while such a command runs under a lease. History lowers such a lease to what the
session measured over its runs, so the load is not counted twice.

The daemon also learns from history. Every released lease records what its session used,
keyed by the command and its directory, so `label` must be the real command. When earlier
runs of the same command needed more than the declared class, the lease reserves the larger
values (p90 of past runs, capped at what the machine can free), and the first `reasons` say
so, for example "cores 11.2 from p90 of 4 past run(s) (declared 8.0)". After 3 runs that used
less, it reserves less: what they used plus 10%, for example "cores 2.2 from p90 of 3 past
run(s) plus 10% (declared 8.0)", never below a `min_cores` or `min_ram_mb` you give. A run that
started short of RAM is left out of history. For its first 15 s a lowered lease still holds
back its declared cores ("7.6 more held by lease 42 for its first 15 s"). All of this is
expected, not errors; keep naming the class. `release_lease` returns what the run used (`run`)
and what the next run would reserve (`next`), and `allot history` shows the median, p90 and max
of each job.

## Benchmarks

Use `kind: benchmark_exclusive` when the output is a measurement someone will compare or
report: `cargo bench` or criterion runs for numbers, `hyperfine`, profiling, latency or
throughput tests, before/after performance comparisons.

Do not use it for correctness: running tests, checking that benches compile
(`cargo bench --no-run`), or a smoke run whose timing nobody reads. Those take a normal lease.

A benchmark lease waits until no other lease is active, then measures the machine for 10
seconds: it starts once total CPU and the busiest GPU engine average at or below 10% over that
window. A single busy second does not restart the wait. If the average stays above the limits,
the lease is granted anyway 60 seconds after the drain, marked as not quiet. (Defaults from
`[benchmark]` in the config: `quiet_cpu_pct`, `quiet_gpu_pct`, `quiet_secs`,
`max_quiet_wait_secs`.) While it waits it blocks every later request so the machine drains,
and while it is active nothing else is granted. Two exceptions (see "Sizing the lease"): a
quick lease may start while the benchmark still waits for longer leases to end, and a
low-impact lease runs beside it at any stage and never delays its drain. That costs every
other session, so:

- Tell the user before acquiring that other sessions will be held back.
- Build first under a normal lease (`cargo bench --no-run`), release it, then acquire the
  benchmark lease for the measuring run only.
- Release it the moment the measurement ends.

While it waits, `verdict.benchmark` says where it stands, by `phase`:

- `draining`: `active_leases` other leases still run; nothing to do but wait.
- `measuring`: `measured_secs` of `needed_secs` averaged so far, with the averages
  (`cpu_avg_pct`, `gpu_avg_pct`).
- `noisy`: the window is above the limits; it starts anyway in `grant_anyway_in_secs`.
  Unrelated background load (a game, a video call) is the usual cause: tell the user what
  the averages are, and that the benchmark will start without quiet unless they close it.

`release_lease` on a benchmark lease returns a `noise` report: average and peak CPU and GPU
load from everything outside your session while it ran, and `quiet_at_start`. Report the
numbers with the results, for example "noise: 1.2% CPU average, 4% peak". When
`quiet_at_start` is false or the averages are more than a few percent, say the numbers may be
disturbed.

## Reporting to the user

Keep it to one line per event, in plain words:

- Queued: "Waiting for a build slot: 1 lease ahead (`cargo build` in another session),
  about 3 min. I'll start when it's granted."
- Long or unknown wait: say why (from `reasons`) in the same one line, then keep waiting.
- Removed from the queue: "The queued `cargo build` was cancelled from Allot, so I didn't
  run it."
- Stopped while running: "`cargo build` was stopped from Allot. Should I retry it or skip
  it?"
- Benchmark: "Waiting for a quiet machine for the benchmark; other sessions' builds are
  held until it finishes." Once it ends, give the noise report with the results.
- Granted after a wait: "Lease granted after 2 min; running `cargo test`."
- Short of RAM: "Granted 2.0 of 4.0 GB, so I'm running `cargo build -j 4`; it will be slower."
- Work with no lease: "Allot saw `python bench.py` keep about 3.5 cores busy without a
  lease; I've leased it now."
- Stopped task still running: "`bash runs.sh` is still running after I stopped it; Kill on
  lease 42 in Allot ends it."
- Resize you answered: "Asked Allot to give `cargo test` its 8 cores back for the test
  phase." A pin: "Pinned `cargo test` here at 6 cores; `allot pins` lists it."

Do not report routine grants that came back `active` at once and whole, or resizes you left
unanswered.
