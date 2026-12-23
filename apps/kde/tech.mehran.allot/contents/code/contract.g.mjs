// Generated from the Rust types behind contract/*.schema.json by
// shared/src/contract/typescript.rs. Do not edit; rerun
// `ALLOT_UPDATE_CONTRACT=1 cargo test -p allot-shared contract` instead.
//
// ES2016 with JSDoc types, so GJS and QML import it as is and tsc checks it. Decode parsed
// JSON with the decode functions at the end: they check every field, fill the defaults allotd
// leaves out, and drop members they do not know, as serde ignores them.

/**
 * Response of `GET /ui/state`: everything the flyout shows, in one poll.
 *
 * @typedef {object} UiState
 * @property {ActiveJob[]} active
 *   Active leases, oldest grant first.
 * @property {EndedLease[]} ended
 *   Leases that ended in the last minute, however they ended, newest first, so the flyout
 *   can hold a card that just went away with how it ended. Older allotd builds send none.
 * @property {number | null} first_session_at_ms
 *   When a Claude session first registered with this install, or `null` when none ever
 *   has, which shows the first-run card.
 * @property {number} generated_at_ms
 *   When the state was built, in milliseconds since the Unix epoch. Elapsed and waited
 *   times are measured against it, so they do not depend on the tray app's clock.
 * @property {Meters} meters
 *   Machine meters for the Resources card.
 * @property {Notice[]} notices
 *   Kills and removals, with whether Claude has been told yet, for clients that know only
 *   these two kinds; `UiState::session_notices` carries every kind.
 * @property {QueuedJob[]} queue
 *   Queued leases, in queue order.
 * @property {RecentRun[]} recent
 *   Recently finished jobs, newest first.
 * @property {HealthResponse} service
 *   The daemon itself.
 * @property {SessionNotice[]} session_notices
 *   Recent notices of every kind, newest first, with whether Claude has been told yet.
 *   Older allotd builds send none.
 * @property {UiSession[]} sessions
 *   Every registered session, with or without leases.
 * @property {UpdateStatus | null} update
 *   Whether a newer release exists and how installing it is going; `null` from allotd builds
 *   that do not check for updates.
 */

/**
 * Response of `POST /leases/{id}/kill`.
 *
 * @typedef {object} KillResponse
 * @property {UnkilledProcess[]} failed
 *   Processes that could not be terminated, with what the OS said.
 * @property {Lease} lease
 *   The lease, ended with cause `killed`.
 * @property {UnkilledProcess[]} spared
 *   Processes in the tree left running on purpose, each with everything below it.
 * @property {KilledProcess[]} terminated
 *   Processes terminated, root first.
 * @property {string | null} untouched_reason
 *   Why no process was terminated: the lease had no bound process tree, or its command had
 *   already ended. The lease ended anyway. `null` when the bound tree was killed.
 */

/**
 * Response of `POST /leases/{id}/remove`.
 *
 * @typedef {object} RemoveResponse
 * @property {Lease} lease
 *   The lease, ended with cause `removed` before it started.
 */

/**
 * Body of `POST /leases/{id}/answer`.
 *
 * @typedef {object} AnswerRequest
 * @property {ResizeAnswer} answer
 *   The answer.
 * @property {number | null} cores
 *   For `more`, the cores to grow to, and for `pin`, the cores to pin; `null` takes the
 *   lease's asked cores. Ignored for `keep`.
 * @property {number | null} ram_mb
 *   The same for RAM, in MB; `null` takes the lease's asked RAM. Ignored for `keep`.
 */

/**
 * Response of `POST /leases/{id}/answer`.
 *
 * @typedef {object} AnswerResponse
 * @property {Lease} lease
 *   The lease after the answer, with its hold.
 * @property {ResizePin | null} pin
 *   The pin the answer stored in `config.toml`; `null` unless the answer was `pin`.
 * @property {LeaseResize | null} resize
 *   The resize the answer made; `null` when the size stayed, as when no room was free or
 *   the lease already had the size.
 */

/**
 * Every allotd setting, page by page, in the order the Settings window shows them.
 *
 * Panels add what holds no key themselves: the Panel page of their own settings, live
 * explanations, the command test, the service status, the config file row and Reset.
 *
 * @typedef {object} SettingsSpec
 * @property {SettingsPageSpec[]} pages
 *   The pages, in window order.
 */

/**
 * The JSON in `~/.allot/stopped.json`.
 *
 * @typedef {object} StopRecord
 * @property {StoppedBy} by
 *   Who stopped it.
 * @property {number} stopped_at_ms
 *   When allotd was stopped, in Unix milliseconds.
 */

/**
 * Response of `GET /settings` and of a `PATCH /settings` that was written.
 *
 * @typedef {object} SettingsState
 * @property {string | null} file_error
 *   Why allotd rejects `config.toml`, if it does. Settings cannot be changed until the
 *   file is fixed by hand.
 * @property {number} listening_port
 *   The port allotd listens on, which differs from `daemon.port` until a restart.
 * @property {string[]} pending_restart
 *   Keys whose saved value takes effect only once allotd restarts, such as `daemon.port`.
 * @property {string} revision
 *   The revision of `config.toml`, to send with the next `PATCH /settings`.
 * @property {SettingsSpec} spec
 *   Every setting allotd owns, with its page, control, range, default, label and help.
 * @property {SettingValue[]} values
 *   The value of every setting on the spec's pages: the file's, or while allotd rejects the
 *   file, the last good values, which stay in effect.
 */

/**
 * Body of `PATCH /settings`.
 *
 * @typedef {object} SettingsPatch
 * @property {Change[]} changes
 *   The changes, written together or not at all. A reset is a change too.
 * @property {string} revision
 *   The revision the changes were made against, from the last `GET /settings`.
 */

/**
 * Body of `POST /settings/preview`.
 *
 * @typedef {object} PreviewRequest
 * @property {Change[]} changes
 *   Unsaved changes, applied on top of the file; none previews the file as it is.
 */

/**
 * What fits on this machine with proposed settings.
 *
 * @typedef {object} FitPreview
 * @property {SizeFit[]} classes
 *   One per class, in `JobClass::ALL` order.
 * @property {number} cpu_busy_pct
 *   The machine's CPU load, as the 10 s average the counts use.
 * @property {KeptFree} kept_free
 *   What the proposed headroom keeps free.
 * @property {SizeFit[]} presets
 *   One per preset, by name.
 */

/**
 * Body of `POST /classify`.
 *
 * @typedef {object} ClassifyRequest
 * @property {Change[]} changes
 *   Unsaved changes, such as edited rules, applied on top of the file.
 * @property {string} line
 *   The command line to test.
 * @property {Shell} shell
 *   The shell the line is written for.
 */

/**
 * How the hook treats a command line under proposed rules.
 *
 * @typedef {object} CommandTest
 * @property {CommandResult[]} commands
 *   Every simple command of the line, in order.
 * @property {ClassSize | null} lease
 *   The one lease the hook asks for: the class of every heavy command combined. `null`
 *   when no command is heavy.
 */

/**
 * Body of a refused settings request. Nothing was written.
 *
 * @typedef {object} SettingsRefusal
 * @property {string} message
 *   What went wrong, as one sentence.
 * @property {FieldError[]} problems
 *   Every rejected value with its key, when values were the cause; empty otherwise.
 * @property {string | null} revision
 *   The file's revision now, when it changed since the request's revision was read.
 */

/**
 * Body of `POST /shutdown` from a panel's Stop service. allotd writes the stop record before
 * it stops, so no session starts it again; a request with no body stops it without one.
 *
 * @typedef {object} ShutdownRequest
 * @property {StoppedBy} by
 *   Who stopped it, for the record.
 */

/**
 * Body of `POST /update/announced`: the panel raised its notification for this release.
 *
 * @typedef {object} AnnounceRequest
 * @property {string} version
 *   The release the notification named, without the leading `v`.
 */

/**
 * How well a GPU source measures something per process.
 *
 * - `exact`: Measured per process.
 * - `estimated`: Measured, but only roughly; the machine total is the reliable figure.
 * - `unavailable`: Not measured: per-process values read 0.
 *
 * @typedef {"exact" | "estimated" | "unavailable"} Accuracy
 */

/**
 * An active lease and the process its command runs as.
 *
 * @typedef {object} ActiveJob
 * @property {HostProcess[]} host_chain
 *   The lease holder and its running ancestors, nearest first, at most 16: the apps that
 *   may show the window the job runs in. Empty when the holder no longer runs, and from
 *   allotd builds before panels brought the host app forward. An ancestor that exited is
 *   left out, so the chain may be short.
 * @property {Lease} lease
 *   The lease.
 * @property {LeaseMemory | null} memory
 *   What the lease holds in memory and the most it has held; `null` before the first
 *   sample after its grant, and from allotd builds that do not measure it.
 * @property {JobProcess | null} process
 *   The command's process, or `null` when the session has no process to show.
 * @property {boolean | null} quiet_at_start
 *   For a benchmark lease, whether the machine was quiet when it was granted; `false` means
 *   it was granted anyway after the longest quiet wait. `null` for other leases and when
 *   the daemon restarted since the grant.
 */

/**
 * The tool call an automatic lease is for.
 *
 * @typedef {object} AutomaticCall
 * @property {string | null} agent_id
 *   Claude Code's ID for the subagent that made the call; `null` for the session's own turn.
 *   Subagents share their parent's session, so only this tells whose turn a lease belongs to.
 * @property {string | null} background_task_id
 *   Claude Code's ID for the background task the call left running (`backgroundTaskId`),
 *   once the call's end reported one; `null` until then and for a call that ran to its end.
 * @property {string} tool_use_id
 *   Claude Code's ID for the tool call whose command the lease reserves resources for.
 */

/**
 * Where a waiting benchmark lease stands, so its holder can report progress.
 *
 * @typedef {(
 *   | BenchmarkProgressDraining
 *   | BenchmarkProgressMeasuring
 *   | BenchmarkProgressNoisy
 * )} BenchmarkProgress
 */

/**
 * Other leases are still active; nothing new starts until they end.
 *
 * @typedef {object} BenchmarkProgressDraining
 * @property {"draining"} phase
 * @property {number} active_leases
 *   Active leases left.
 */

/**
 * The machine has drained and its background load is being averaged.
 *
 * @typedef {object} BenchmarkProgressMeasuring
 * @property {"measuring"} phase
 * @property {number} cpu_avg_pct
 *   Average total CPU load so far, in percent.
 * @property {number} gpu_avg_pct
 *   Average load of the busiest GPU engine so far, in percent.
 * @property {number} measured_secs
 *   Seconds averaged so far.
 * @property {number} needed_secs
 *   Seconds the average must cover.
 */

/**
 * The average is above the quiet limits. The lease is granted anyway, marked as not
 * quiet, once `grant_anyway_in_secs` have passed.
 *
 * @typedef {object} BenchmarkProgressNoisy
 * @property {"noisy"} phase
 * @property {number} cpu_avg_pct
 *   Average total CPU load over the quiet window, in percent.
 * @property {number} cpu_limit_pct
 *   CPU limit of a quiet machine.
 * @property {number} gpu_avg_pct
 *   Average load of the busiest GPU engine over the quiet window, in percent.
 * @property {number} gpu_limit_pct
 *   GPU limit of a quiet machine.
 * @property {number} grant_anyway_in_secs
 *   Seconds until the lease is granted without quiet.
 */

/**
 * One end of a number's range.
 *
 * @typedef {object} Bound
 * @property {boolean} exclusive
 *   Whether the limit itself is out of range.
 * @property {number} value
 *   The limit.
 */

/**
 * One process, identified across PID reuse.
 *
 * @typedef {object} BoundProcess
 * @property {number} pid
 *   Process ID.
 * @property {number} start_time
 *   Start time of `pid` in seconds since the Unix epoch, as in `Holder::pid_start_time`.
 */

/**
 * One change to `config.toml`. Keys are the spec's dotted keys, such as
 * `admission.headroom_pct`; tables are a size table's key, `classes` or `presets`.
 *
 * @typedef {(
 *   | ChangeSetSwitch
 *   | ChangeSetNumber
 *   | ChangeSetList
 *   | ChangeSetRules
 *   | ChangeSetPins
 *   | ChangeSetRow
 *   | ChangeResetRow
 *   | ChangeReset
 * )} Change
 */

/**
 * Turns a switch on or off. A switch set to its default is removed from the file instead,
 * so the file lists only what differs, and an allotd that predates a newer switch still
 * reads a file that has not turned it away from its default.
 *
 * @typedef {object} ChangeSetSwitch
 * @property {"set_switch"} kind
 * @property {string} key
 *   The switch's key.
 * @property {boolean} value
 *   The new state.
 */

/**
 * Sets a number, in the unit of its setting. A whole number is written as an integer
 * for whole-number settings and as a float, such as `8.0`, for the others.
 *
 * @typedef {object} ChangeSetNumber
 * @property {"set_number"} kind
 * @property {string} key
 *   The number's key.
 * @property {number} value
 *   The new value.
 */

/**
 * Replaces a list of strings, such as `classifier.light_flags`, as a whole.
 *
 * @typedef {object} ChangeSetList
 * @property {"set_list"} kind
 * @property {string} key
 *   The list's key.
 * @property {string[]} value
 *   The new list.
 */

/**
 * Replaces `classifier.rules` as a whole. An empty list is written as `rules = []`, so
 * no rule applies; `Change::Reset` of `classifier.rules` brings back the built-in ones.
 *
 * @typedef {object} ChangeSetRules
 * @property {"set_rules"} kind
 * @property {HeavyRule[]} rules
 *   The rules, in matching order.
 */

/**
 * Replaces `resize.pins` as a whole; an empty list removes the key, as no job is pinned
 * by default.
 *
 * @typedef {object} ChangeSetPins
 * @property {"set_pins"} kind
 * @property {ResizePin[]} pins
 *   The pins, each job at most once.
 */

/**
 * Sets every field of a class or preset, adding the preset when it is new. A field is
 * written when the file already has it or it differs from the row's default.
 *
 * @typedef {object} ChangeSetRow
 * @property {"set_row"} kind
 * @property {number | null} min_cores
 *   The fewest cores a lease of it may start with; `null` leaves it automatic.
 * @property {number | null} min_ram_mb
 *   The least RAM a lease of it may start with, or 0 for no minimum, so its RAM fits
 *   whole. `null`, which is all a panel that does not know the minimum can send, keeps
 *   the one in the file, also when the change renames the row.
 * @property {string} name
 *   The row, such as `cpu_heavy` or a preset's name.
 * @property {JobProfile} profile
 *   The row's values.
 * @property {string} table
 *   The size table, `classes` or `presets`.
 */

/**
 * Removes a class or preset from the file: a built-in row takes its defaults again, and
 * a preset of the user's own is deleted. A rename is this and a `Change::SetRow`.
 *
 * @typedef {object} ChangeResetRow
 * @property {"reset_row"} kind
 * @property {string} name
 *   The row.
 * @property {string} table
 *   The size table, `classes` or `presets`.
 */

/**
 * Removes a setting from the file so its default applies, or with a size table's key,
 * every row of it.
 *
 * @typedef {object} ChangeReset
 * @property {"reset"} kind
 * @property {string} key
 *   The setting's key.
 */

/**
 * One value of a choice.
 *
 * @typedef {object} ChoiceOption
 * @property {string} label
 *   The value as the panel shows it.
 * @property {string} value
 *   The value written to the file.
 */

/**
 * A class with the size the proposed settings give it.
 *
 * @typedef {object} ClassSize
 * @property {JobClass} class
 *   The lease class.
 * @property {number} min_cores
 *   The fewest cores a lease of it starts with: its own minimum, or the automatic one.
 * @property {JobProfile} profile
 *   What a lease of it asks for.
 */

/**
 * How the rules treat one simple command.
 *
 * - `heavy`: A rule matches, so it needs a lease.
 * - `print_only`: A rule matches, but a light flag makes it only print and exit.
 * - `not_heavy`: No rule matches.
 *
 * @typedef {"heavy" | "print_only" | "not_heavy"} CommandKind
 */

/**
 * One simple command of a tested line.
 *
 * @typedef {object} CommandResult
 * @property {string} command
 *   Its words joined by spaces, wrappers such as `sudo` included.
 * @property {string | null} flag
 *   The first light flag among its arguments, for a print-only command.
 * @property {CommandKind} kind
 *   How the proposed rules treat it.
 * @property {number | null} rule_index
 *   Position of the first matching rule, from 0, for a heavy command.
 * @property {ClassSize | null} size
 *   The lease a heavy command needs on its own; `null` for the others.
 */

/**
 * Processor load.
 *
 * @typedef {object} CpuMeter
 * @property {number[]} history_pct
 *   Recent once-a-second loads for the sparkline, oldest first, at most 24.
 * @property {number} logical_cores
 *   Number of logical processors.
 * @property {number} reserved_cores
 *   Logical cores reserved by active leases.
 * @property {number} usage_pct
 *   Total load over the last second, as a percentage of all logical processors.
 */

/**
 * Space and activity of one fixed drive.
 *
 * @typedef {object} DriveUsage
 * @property {string} name
 *   Drive letter with its colon on Windows, for example `C:`; mount point elsewhere, for
 *   example `/home`.
 * @property {number} read_bytes_per_sec
 *   Bytes read per second over the last second.
 * @property {number} total_mb
 *   Capacity of the volume.
 * @property {number} used_mb
 *   Space in use.
 * @property {number} write_bytes_per_sec
 *   Bytes written per second over the last second.
 */

/**
 * Why a lease ended.
 *
 * Kept apart from `LeaseState`, whose values are fixed by the database's CHECK constraints
 * and by older `allot-mcp` builds that reject unknown states.
 *
 * - `released`: Its holder released it.
 * - `expired`: The daemon ended it because the heartbeat stopped or the holder died.
 * - `killed`: The user stopped the job and its process tree.
 * - `removed`: The user removed the request from the queue before it started.
 *
 * @typedef {"released" | "expired" | "killed" | "removed"} EndCause
 */

/**
 * A lease that ended a moment ago: released by its holder, ended by allotd, killed or removed.
 *
 * @typedef {object} EndedLease
 * @property {EndCause} cause
 *   How it ended.
 * @property {string} command
 *   The lease's label, usually the command.
 * @property {number} ended_at_ms
 *   When it ended, in milliseconds since the Unix epoch.
 * @property {number | null} granted_at_ms
 *   When it was granted, or `null` for a request that never started.
 * @property {number} lease_id
 *   The lease.
 * @property {string} reason
 *   allotd's reason for the end, for example "no command running and the session idle for
 *   180s"; empty when none was recorded.
 * @property {string} session
 *   Session that held it.
 */

/**
 * Caps the OS enforces on a lease's cgroup; each is `null` when not enforced.
 *
 * @typedef {object} EnforcedLimits
 * @property {number | null} cpu_cores
 *   CPU time limit in logical cores.
 * @property {number | null} memory_high_mb
 *   Memory above which the OS throttles the command and reclaims its memory.
 * @property {number | null} memory_max_mb
 *   Memory at which the OS kills the command.
 */

/**
 * A value of the configuration outside what it allows: its key and what it must be.
 *
 * @typedef {object} FieldError
 * @property {string} key
 *   The value's dotted key, such as `admission.headroom_pct`, `presets.big.min_cores` or
 *   `classifier.rules[2].program`. A preset's name is reported as `presets.<name>`.
 * @property {string} message
 *   What the value must be, such as `must be at least 0 and below 100`.
 */

/**
 * How many jobs of one size start, one after another, in a given room.
 *
 * @typedef {object} Fits
 * @property {number} full
 *   Jobs that get every core they ask for.
 * @property {boolean} more
 *   Whether more would still fit after the count's limit of 99 jobs.
 * @property {number} shrunk
 *   Jobs after those that start shrunk, each counted at its minimum cores and RAM.
 */

/**
 * What hides load from a session's measurement while a bound command runs. Generated
 * clients read a cause they do not know as `unknown`.
 *
 * - `no_holder_job`: Windows: the holder runs without a strict job, so processes that leave its tree are
 *   not counted.
 * - `left_job`: Windows: a process of the bound command runs outside the holder's job (a Microsoft
 *   Store app such as its `pwsh.exe`), so what it leaves behind is not counted.
 * - `launcher`: A program that runs load in a VM, a service or a scheduler (`wsl`, `docker`,
 *   `schtasks`, `systemd-run`, ...) runs in the session.
 * - `unknown`: A value this build does not know, from a newer allotd.
 *
 * @typedef {"no_holder_job" | "left_job" | "launcher" | "unknown"} GapCause
 */

/**
 * One GPU adapter.
 *
 * @typedef {object} GpuMeter
 * @property {number} busiest_pct
 *   Load of the busiest engine group over the last second, in percent.
 * @property {string} name
 *   Adapter name, for example `NVIDIA GeForce RTX 4070`.
 * @property {Accuracy} process_load
 *   How well each job's GPU load is measured on this adapter.
 * @property {number} reserved_pct
 *   Engine load reserved by active leases, in percent. Leases reserve on the adapter with
 *   the most video memory only, so it is 0 on every other adapter.
 * @property {number} reserved_vram_mb
 *   Video memory reserved by active leases; 0 on every adapter but the reserving one. On a
 *   unified-memory adapter it comes out of RAM, on top of the RAM meter's reservation.
 * @property {boolean} unified_memory
 *   Whether the adapter's video memory is the machine's RAM, as on Apple Silicon.
 * @property {number | null} vram_total_mb
 *   Dedicated video memory installed, when the OS reports it; `null` on a unified-memory
 *   adapter.
 * @property {number} vram_used_mb
 *   Dedicated video memory in use; on a unified-memory adapter, the RAM the GPU has
 *   allocated.
 */

/**
 * Response of `GET /health`.
 *
 * @typedef {object} HealthResponse
 * @property {string | null} config_error
 *   Why the last change to `config.toml` was rejected; the daemon keeps the config it had
 *   until the file is fixed.
 * @property {number} pid
 *   Daemon process ID.
 * @property {number} uptime_secs
 *   Seconds since the daemon started.
 * @property {string} version
 *   Daemon version, from its `Cargo.toml`.
 */

/**
 * Marks a simple command as heavy when its program and arguments match.
 *
 * Matching ignores case, and `*` matches any run of characters.
 *
 * @typedef {object} HeavyRule
 * @property {string[]} args
 *   Any one of these makes the command heavy; empty matches any arguments. A pattern that
 *   starts with `-` matches that flag anywhere in the command; any other pattern matches
 *   the first positional argument (the first one not starting with `-` or `+`).
 * @property {JobClass} class
 *   Class the matched command needs a lease for.
 * @property {string} program
 *   Program name without directory or extension, for example `cargo` or `python*`.
 */

/**
 * The process a session's leases live and die with.
 *
 * @typedef {object} Holder
 * @property {number} pid
 *   PID of the session's Claude Code process (`claude.exe` on Windows, `claude` elsewhere),
 *   the direct parent of its MCP server and its hooks.
 * @property {number} pid_start_time
 *   Start time of `pid` in seconds since the Unix epoch. Every OS reuses PIDs, so a process
 *   with the same PID but another start time is not the holder.
 * @property {string} session
 *   Session the leases belong to.
 */

/**
 * One process of a job's host chain.
 *
 * @typedef {object} HostProcess
 * @property {string | null} exe
 *   Full path of the executable; `null` when it could not be read.
 * @property {string} name
 *   Executable name, for example `WindowsTerminal.exe`.
 * @property {number} pid
 *   Process ID.
 * @property {number} start_time
 *   Start time in seconds since the Unix epoch, which tells a reused PID apart.
 */

/**
 * How a lease's processes are found and stopped.
 *
 * - `cgroup`: A cgroup of its own: exact usage, and a kill ends every process in it at once.
 * - `tree`: The process tree under the command's root, followed sample by sample.
 *
 * @typedef {"cgroup" | "tree"} IsolationKind
 */

/**
 * Named job profiles. Their values come from the `[classes]` section of the config.
 *
 * - `light`: Short jobs that barely load the machine.
 * - `cpu_heavy`: Compiles, test suites, and other CPU-bound work.
 * - `gpu_heavy`: Training, rendering, games, and other GPU-bound work.
 * - `mixed`: Jobs that load both the CPU and the GPU.
 *
 * @typedef {"light" | "cpu_heavy" | "gpu_heavy" | "mixed"} JobClass
 */

/**
 * The process shown for a job.
 *
 * @typedef {object} JobProcess
 * @property {boolean} bound
 *   Whether it belongs to the command's bound process tree, the only tree a kill ends: its
 *   busiest process, or its root while the tree is idle. `false` means it is the session's
 *   busiest process, shown for display only.
 * @property {string | null} exe
 *   Full path of the executable, for its icon; `null` when it could not be read.
 * @property {string} name
 *   Executable name, for example `cargo.exe`.
 * @property {number} pid
 *   Process ID.
 */

/**
 * Resources a job is expected to need while it runs.
 *
 * @typedef {object} JobProfile
 * @property {number} cores
 *   Logical cores the job keeps busy.
 * @property {number} est_secs
 *   Expected run time.
 * @property {number} gpu_pct
 *   GPU engine load as a percentage of one adapter.
 * @property {number} ram_mb
 *   Peak resident memory.
 * @property {number} vram_mb
 *   Peak dedicated video memory.
 */

/**
 * What the headroom keeps free of the whole machine.
 *
 * @typedef {object} KeptFree
 * @property {number} cores
 *   Logical cores kept free.
 * @property {number | null} gpu_pct
 *   Share of the primary GPU kept free, or `null` without a GPU.
 * @property {number} ram_mb
 *   Memory kept free.
 * @property {number} total_cores
 *   The machine's logical cores.
 * @property {number} total_ram_mb
 *   The machine's memory.
 * @property {number | null} total_vram_mb
 *   The primary GPU's video memory, under the same conditions.
 * @property {number | null} vram_mb
 *   Video memory kept free, or `null` when there is no GPU, its size is unknown, or it
 *   shares RAM.
 */

/**
 * A process a kill terminated.
 *
 * @typedef {object} KilledProcess
 * @property {string} name
 *   Executable name, for example `cargo.exe`.
 * @property {number} pid
 *   Process ID.
 */

/**
 * A reservation of machine resources for one job.
 *
 * @typedef {object} Lease
 * @property {number | null} asked_cores
 *   Cores the request asked for, after history raised them; `null` for leases from before
 *   minimums were recorded, which asked for `profile.cores`.
 * @property {number | null} asked_ram_mb
 *   RAM the request asked for, in MB, after history raised or lowered it; `null` for leases
 *   from before it was recorded, which asked for `profile.ram_mb`.
 * @property {AutomaticCall | null} automatic
 *   The tool call the hook took the lease for, which ends with that call; `null` for a lease
 *   a session asked for itself.
 * @property {LeaseBinding[]} bindings
 *   The commands the lease's holder reported running under it, oldest report first: every
 *   one that runs or may still start, and the newest even after it ended. Empty until the
 *   hook reports one.
 * @property {JobClass | null} class
 *   Class the profile was taken from, or `null` for a custom profile.
 * @property {string} cwd
 *   Working directory of the command, or empty when the requester did not say.
 * @property {number | null} declared_cores
 *   Cores the request declared before history lowered them; `null` when history did not
 *   lower them. A lowered lease counts at these cores for its first seconds, before its
 *   job's load shows in the 10 s averages.
 * @property {EndCause | null} end_cause
 *   Why the lease ended; `null` while it is queued or active, and for leases that ended
 *   before causes were recorded.
 * @property {number | null} ended_at_ms
 *   When the lease was released or expired.
 * @property {number} expires_at_ms
 *   When the lease expires unless a heartbeat arrives first.
 * @property {number | null} granted_at_ms
 *   When the lease became active.
 * @property {Holder} holder
 *   Session that owns the lease.
 * @property {number} id
 *   Lease ID.
 * @property {LeaseIsolation | null} isolation
 *   How the lease's command is kept apart from the rest of the machine; `null` where allotd
 *   does not report it, as on Windows.
 * @property {LeaseKind} kind
 *   How the lease shares the machine.
 * @property {string} label
 *   What the lease is for, usually the command that will run.
 * @property {number | null} min_cores
 *   The fewest cores the lease may start with; `null` for leases from before minimums were
 *   recorded, which may not shrink.
 * @property {number | null} min_ram_mb
 *   The least RAM the lease may start with, in MB; `null` when nothing named a minimum, so
 *   its RAM fits whole.
 * @property {JobProfile} profile
 *   Resources reserved while the lease is active. Its cores and RAM are what the lease was
 *   granted, which is less than `asked_cores` and `asked_ram_mb` when the grant shrank to fit.
 * @property {number} requested_at_ms
 *   When the lease was requested, in milliseconds since the Unix epoch.
 * @property {ResizeHold | null} resize_hold
 *   How an answer to a resize holds the lease; `null` while allotd resizes it freely.
 * @property {LeaseResize[]} resizes
 *   Every time allotd resized the lease while it ran, oldest first; empty when it never did.
 *   `profile` holds the cores and RAM after the newest one.
 * @property {LeaseState} state
 *   Lifecycle state.
 */

/**
 * A command a lease covers, as the PreToolUse hook or `allot guard` reported it, and the
 * process tree it runs as once that is found. A lease keeps one per reported tool call and one
 * per guard process.
 *
 * @typedef {object} LeaseBinding
 * @property {number} bound_at_ms
 *   When the command was reported, in milliseconds since the Unix epoch. Processes that
 *   started before it are never part of the command.
 * @property {boolean} guard
 *   Whether `allot guard` reported the command. Its root is the guard process from the
 *   start and is never replaced; the command is the tree below it.
 * @property {BoundProcess | null} root
 *   Root of the command's process tree; `null` until it is found.
 * @property {string} tool_use_id
 *   Claude Code's ID for the tool call that runs the command, or, for a guard, an ID made
 *   from the guard process.
 */

/**
 * How a lease's command is accounted for and stopped.
 *
 * @typedef {object} LeaseIsolation
 * @property {IsolationKind} kind
 *   Whether the command runs in its own cgroup or is followed as a process tree.
 * @property {EnforcedLimits} limits
 *   Caps the OS enforces on the command.
 * @property {string | null} scope
 *   Name of the systemd scope that holds the command, for example
 *   `allot-lease-42.scope`; `null` without a cgroup.
 */

/**
 * How a lease shares the machine.
 *
 * - `normal`: Runs alongside other leases as long as their reservations fit.
 * - `benchmark_exclusive`: Runs alone on a quiet machine so that measurements are not disturbed.
 *
 * @typedef {"normal" | "benchmark_exclusive"} LeaseKind
 */

/**
 * What an active lease holds in memory, as allotd measures it while the lease runs.
 *
 * @typedef {object} LeaseMemory
 * @property {boolean} complete
 *   Whether `peak_mb` is the lease's whole peak. When `false` some of its memory may have
 *   gone unmeasured, so the true peak can be higher.
 * @property {number} current_mb
 *   What the lease holds now, in MB: on Windows the committed memory of the processes
 *   started since its grant, on Linux the memory charged to its cgroup without the file
 *   cache, swap included.
 * @property {number} peak_mb
 *   The most it has held since its grant, in MB.
 * @property {boolean} whole_session
 *   Whether the figures are those of the holder's whole session, because the lease has no
 *   job or cgroup of its own. Such a peak is never complete.
 */

/**
 * One change of a running lease's reservation: made by allotd from what the lease measured,
 * or by an answer to a resize.
 *
 * @typedef {object} LeaseResize
 * @property {number} at_ms
 *   When the lease was resized, in milliseconds since the Unix epoch.
 * @property {ResizeCause} cause
 *   Why allotd resized it.
 * @property {number} from_cores
 *   Cores reserved before.
 * @property {number | null} from_ram_mb
 *   RAM reserved before, in MB; `null` for a resize that left RAM alone.
 * @property {number | null} measured_cores
 *   The average cores the lease used over the window that decided it, or `null` when no
 *   measurement decided it.
 * @property {number | null} measured_ram_mb
 *   The peak RAM, in MB, the lease used over the window that decided it, or `null` when no
 *   measurement of RAM decided it.
 * @property {number} to_cores
 *   Cores reserved after.
 * @property {number | null} to_ram_mb
 *   RAM reserved after, in MB; `null` for a resize that left RAM alone.
 */

/**
 * Where a lease is in its lifecycle.
 *
 * - `queued`: Waiting for resources.
 * - `active`: Granted; its reservation counts against the machine.
 * - `released`: Released by its holder.
 * - `expired`: Ended by the daemon because the heartbeat stopped or the holder died.
 *
 * @typedef {"queued" | "active" | "released" | "expired"} LeaseState
 */

/**
 * One reason a session's usage may be missing load.
 *
 * @typedef {object} MeasurementGap
 * @property {GapCause} cause
 *   What hides the load.
 * @property {string | null} name
 *   That process's executable name.
 * @property {number | null} pid
 *   The process that shows it, when one does.
 */

/**
 * Machine meters with the share that leases reserve.
 *
 * @typedef {object} Meters
 * @property {CpuMeter} cpu
 *   Processor load.
 * @property {DriveUsage[]} drives
 *   Every fixed drive, by drive letter on Windows and by mount point elsewhere.
 * @property {GpuMeter[]} gpus
 *   Every GPU adapter.
 * @property {number} headroom_pct
 *   Percentage of each resource that leases never take, from `admission.headroom_pct`.
 * @property {RamMeter} ram
 *   Physical memory.
 */

/**
 * Load from processes outside the holder's session while a benchmark lease was active.
 *
 * CPU is the summed per-process load of every other session and of processes outside all
 * sessions. Kernel and interrupt time belongs to no process, so it is not counted: it would
 * otherwise charge the benchmark's own system time as noise.
 *
 * @typedef {object} NoiseReport
 * @property {number} avg_cpu_pct
 *   Average CPU load of other processes, as a percentage of all logical processors.
 * @property {number} avg_gpu_pct
 *   Average GPU engine load of other processes, as a percentage of one adapter.
 * @property {number} peak_cpu_pct
 *   Peak CPU load of other processes.
 * @property {number} peak_gpu_pct
 *   Peak GPU engine load of other processes.
 * @property {boolean} quiet_at_start
 *   Whether the machine met the quiet limits when the lease was granted. `false` means it
 *   was granted anyway after the longest quiet wait.
 */

/**
 * A kill or removal that Claude must hear about once.
 *
 * @typedef {object} Notice
 * @property {EndCause} cause
 *   What the user did: `EndCause::Killed` or `EndCause::Removed`.
 * @property {string} command
 *   The lease's label, usually the command.
 * @property {number | null} delivered_at_ms
 *   When a hook or tool result told the session, or `null` while it has not been told.
 * @property {number} ended_at_ms
 *   When the lease ended, in milliseconds since the Unix epoch.
 * @property {number} lease_id
 *   Lease the notice is about. A lease ends once, so this also identifies the notice.
 * @property {string} session
 *   Session to tell.
 * @property {string | null} tool_use_id
 *   Claude Code's ID for the tool call the lease was bound to, or `null` when no hook
 *   reported one. A hook compares it with its own call to say "this command".
 */

/**
 * What a session notice is about. Generated clients read a kind they do not know as
 * `unknown`, so a later allotd can add kinds that older panels skip.
 *
 * - `killed`: The user stopped one of the session's jobs.
 * - `removed`: The user removed one of the session's queued requests.
 * - `unleased_load`: The session kept the machine busy with no active lease.
 * - `resized`: allotd resized one of the session's running leases to what it measured.
 * - `unknown`: A value this build does not know, from a newer allotd.
 *
 * @typedef {"killed" | "removed" | "unleased_load" | "resized" | "unknown"} NoticeKind
 */

/**
 * The lease a kill, removal or resize notice is about.
 *
 * @typedef {object} NoticeLease
 * @property {string} command
 *   The lease's label, usually the command.
 * @property {number} lease_id
 *   The lease.
 * @property {string | null} tool_use_id
 *   Claude Code's ID for the newest tool call the lease was bound to, or `null` when no hook
 *   reported one. A hook compares it with its own call to say "this command".
 */

/**
 * A switch that turns a numeric feature off by writing one value.
 *
 * @typedef {object} OffSwitch
 * @property {string} help
 *   The switch's help.
 * @property {string} label
 *   The switch's label, describing the on state.
 * @property {number} value
 *   The value written while the switch is off.
 */

/**
 * An operating system a panel runs on.
 *
 * - `windows`: The Windows tray.
 * - `macos`: The macOS menu bar app.
 * - `linux`: The GNOME extension and the KDE widget.
 *
 * @typedef {"windows" | "macos" | "linux"} Platform
 */

/**
 * What a number counts.
 *
 * - `percent`: A share from 0 to 100.
 * - `runs`: A number of job runs.
 * - `days`: A number of days.
 * - `seconds`: A duration in seconds; panels may show it in minutes or hours.
 * - `cores`: Logical cores; fractions are allowed.
 * - `megabytes`: Memory in megabytes; panels may show it in gigabytes.
 * - `port`: A TCP port, shown without digit grouping.
 *
 * @typedef {"percent" | "runs" | "days" | "seconds" | "cores" | "megabytes" | "port"} Quantity
 */

/**
 * A queued lease and why it waits.
 *
 * @typedef {object} QueuedJob
 * @property {Lease} lease
 *   The lease.
 * @property {number} position
 *   Place in the queue, starting at 1.
 * @property {Verdict} verdict
 *   Why it waits, the expected wait, and benchmark progress when it is a benchmark.
 */

/**
 * Physical memory.
 *
 * @typedef {object} RamMeter
 * @property {number} reserved_mb
 *   Memory reserved by active leases.
 * @property {number} total_mb
 *   Installed physical memory.
 * @property {number} used_mb
 *   Physical memory in use.
 */

/**
 * A finished job.
 *
 * @typedef {object} RecentRun
 * @property {string} command
 *   The lease's label, usually the command as it was run.
 * @property {string} cwd
 *   Working directory of the command.
 * @property {boolean} cwd_openable
 *   Whether `RecentRun::cwd` is a whole path the panel may open, as
 *   `UiSession::cwd_openable` says.
 * @property {JobProfile} declared
 *   Profile the lease reserved.
 * @property {EndCause | null} end_cause
 *   Why it ended; `null` for runs recorded before causes were.
 * @property {number} ended_at_ms
 *   End of the run, in milliseconds since the Unix epoch.
 * @property {number | null} lease_id
 *   Lease the job ran under, if the lease is still stored.
 * @property {NoiseReport | null} noise
 *   Background load during the run; present only for benchmark leases.
 * @property {string | null} session
 *   Session that ran it; `null` for runs recorded before sessions were.
 * @property {number} started_at_ms
 *   Start of the run, in milliseconds since the Unix epoch.
 * @property {RunStats | null} stats
 *   Median, p90 and max of the job's runs, as `allot history` shows them; `null` when no run
 *   of the job counts, and from older daemons.
 */

/**
 * A switch another setting depends on.
 *
 * @typedef {object} Requirement
 * @property {string} key
 *   The switch's key.
 * @property {string} note
 *   Shown under the disabled setting while the switch is off.
 */

/**
 * An answer to a resize of a running lease. Leaving a resize unanswered accepts it.
 *
 * - `more`: Grow to the cores and RAM asked for, as far as the room free now allows, and resize no
 *   more in this run.
 * - `keep`: Go back to the size before allotd's last resize, as far as the room allows, and resize
 *   no more in this run.
 * - `pin`: Pin the job's size: this run takes it as far as the room allows, and every later run
 *   reserves it and is never lowered.
 *
 * @typedef {"more" | "keep" | "pin"} ResizeAnswer
 */

/**
 * Why allotd resized a running lease. Generated clients read a cause they do not know as
 * `unknown`, so a later allotd can add causes that older panels show without one.
 *
 * - `measured_below`: The lease used well below its reservation for a whole window, so it was lowered.
 * - `measured_above`: The lease used more cores or RAM than its reservation, so it grew into room that was
 *   free. The same resize may lower the other one.
 * - `asked_more`: Its holder or the user asked for more, which it took from room that was free.
 * - `kept`: Its holder or the user kept the size it had before allotd's last resize.
 * - `pinned`: Its holder or the user pinned its job's size, which the lease took.
 * - `unknown`: A value this build does not know, from a newer allotd.
 *
 * @typedef {(
 *   | "measured_below"
 *   | "measured_above"
 *   | "asked_more"
 *   | "kept"
 *   | "pinned"
 *   | "unknown"
 * )} ResizeCause
 */

/**
 * How an answer to a resize holds a running lease. Generated clients read a hold they do not
 * know as `unknown`.
 *
 * - `held`: Not resized again in this run: its holder or the user asked for more or kept its size.
 * - `pinned`: Its job's size is pinned: never lowered, and grown back up to the pin when room frees.
 * - `unknown`: A value this build does not know, from a newer allotd.
 *
 * @typedef {"held" | "pinned" | "unknown"} ResizeHold
 */

/**
 * A job whose size is pinned, so its leases are never lowered.
 *
 * @typedef {object} ResizePin
 * @property {number} cores
 *   The cores every lease of the job reserves.
 * @property {string} job
 *   The job's fingerprint, as `allot history` prints it: its command, `|`, and its working
 *   directory.
 * @property {number | null} ram_mb
 *   The RAM, in MB, every lease of the job reserves; `null` pins cores only.
 */

/**
 * Resources used by a process or a group of processes, in the units of `JobProfile`.
 *
 * @typedef {object} ResourceUsage
 * @property {number} cores
 *   CPU load in logical cores, for example `2.5` for two and a half busy cores.
 * @property {number} gpu_pct
 *   GPU engine load as a percentage of one adapter.
 * @property {number} ram_mb
 *   Resident memory; on macOS the physical footprint, as Activity Monitor shows it.
 * @property {number} vram_mb
 *   Dedicated video memory.
 */

/**
 * The name field of a row the user adds or renames.
 *
 * @typedef {object} RowName
 * @property {string} help
 *   The field's help.
 * @property {string} label
 *   The field's label.
 * @property {string} pattern
 *   A regular expression the whole name must match. A name must also differ from every
 *   other row's and from every class's.
 */

/**
 * Median, p90 and max of what a job's runs used: the newest runs that did not overlap another
 * lease of their session, start with less RAM than they asked for, or get killed, at most as
 * many as an estimate reads.
 * Cores and GPU load are each run's average while its session was busy, RAM and VRAM its
 * peak, and `est_secs` its run time.
 *
 * @typedef {object} RunStats
 * @property {JobProfile} max
 *   Highest of each value.
 * @property {JobProfile} median
 *   Nearest-rank median of each value.
 * @property {JobProfile} p90
 *   Nearest-rank 90th percentile of each value, which estimates raise and lower to.
 * @property {number} runs
 *   Runs the statistics come from.
 */

/**
 * Something a Claude session must hear about once, through a hook or a tool result.
 *
 * @typedef {object} SessionNotice
 * @property {number} at_ms
 *   When it happened: when the lease ended for a kill or removal, when allotd raised it
 *   otherwise. Milliseconds since the Unix epoch.
 * @property {number | null} delivered_at_ms
 *   When a hook or tool result told the session, or `null` while it has not been told.
 * @property {number} id
 *   Identifies the notice.
 * @property {NoticeKind} kind
 *   What happened.
 * @property {NoticeLease | null} lease
 *   The lease a kill or removal ended, or the lease allotd resized; `null` for the other
 *   kinds.
 * @property {UnleasedLoad | null} load
 *   What an unleased-load notice saw; `null` for the other kinds.
 * @property {LeaseResize | null} resize
 *   How a resized notice's lease changed; `null` for the other kinds.
 * @property {string} session
 *   Session to tell.
 */

/**
 * How a setting is edited. Generated clients read a kind they do not know as `unknown`, so a
 * later allotd can add kinds that older panels skip.
 *
 * @typedef {(
 *   | SettingControlSwitch
 *   | SettingControlNumber
 *   | SettingControlText
 *   | SettingControlChoice
 *   | SettingControlStringList
 *   | SettingControlSizeTable
 *   | SettingControlRuleList
 *   | SettingControlPinList
 *   | SettingControlUnknown
 * )} SettingControl
 */

/**
 * On or off.
 *
 * @typedef {object} SettingControlSwitch
 * @property {"switch"} kind
 * @property {boolean} default
 *   The value while the key is not in the file.
 */

/**
 * A number in a unit, written to the file in that unit.
 *
 * @typedef {object} SettingControlNumber
 * @property {"number"} kind
 * @property {string | null} automatic
 *   How the value is worked out while the key is left out, when it may be, shown
 *   beside an Automatic choice.
 * @property {number | null} default
 *   The value while the key is not in the file. In a table's fields, the value a new
 *   row starts with, or `null` when a new row must give one or `automatic` applies.
 * @property {boolean} integer
 *   Whether only whole numbers are allowed.
 * @property {Bound | null} max
 *   The largest value allowed, if any besides `max_key`.
 * @property {string | null} max_key
 *   A setting this value must be at most, by key; in a table, a field of the same row.
 * @property {Bound | null} min
 *   The smallest value allowed, if any besides `min_key`.
 * @property {string | null} min_key
 *   A setting this value must be at least, by key; in a table, a field of the same row.
 * @property {OffSwitch | null} off
 *   A switch in front of the number, when one value turns the feature off.
 * @property {Quantity} quantity
 *   What the number counts, which picks its unit and display.
 */

/**
 * A line of text, never blank.
 *
 * @typedef {object} SettingControlText
 * @property {"text"} kind
 * @property {string | null} pattern
 *   A regular expression the whole text must match, if any.
 */

/**
 * One of a fixed set of values.
 *
 * @typedef {object} SettingControlChoice
 * @property {"choice"} kind
 * @property {string | null} default
 *   The value a new item starts with, or `null` when one must be picked.
 * @property {ChoiceOption[]} options
 *   The values in display order.
 */

/**
 * A list of strings without blank entries; a list in the file replaces the default list.
 *
 * @typedef {object} SettingControlStringList
 * @property {"string_list"} kind
 * @property {string[]} default
 *   The list while the key is not in the file.
 */

/**
 * Named rows of sizes, such as `[classes.cpu_heavy]`, edited one row at a time. A row
 * in the file changes only the fields it names.
 *
 * @typedef {object} SettingControlSizeTable
 * @property {"size_table"} kind
 * @property {SettingSpec[]} added_fields
 *   Fields of every row that came after panels had shipped, kept apart since those
 *   panels show every field of `fields` and drop one they cannot save. A panel shows
 *   the ones it knows by their key and leaves out the others.
 * @property {SettingSpec[]} fields
 *   The fields of every row.
 * @property {RowName | null} new_row_name
 *   How a row added by the user is named, or `null` when rows cannot be added,
 *   renamed or deleted.
 * @property {SizeRowSpec[]} rows
 *   The built-in rows with their defaults, which always exist.
 */

/**
 * An ordered list of heavy-command rules, always written whole. A list in the file, even
 * an empty one, replaces the default list; removing the key brings the default back.
 *
 * @typedef {object} SettingControlRuleList
 * @property {"rule_list"} kind
 * @property {HeavyRule[]} default
 *   The list while the key is not in the file.
 * @property {SettingSpec[]} fields
 *   The fields of every rule.
 */

/**
 * The jobs whose size is pinned, `resize.pins`, always written whole; empty while the
 * key is not in the file. Pins are added by answering a resize, so panels edit and remove
 * them only.
 *
 * @typedef {object} SettingControlPinList
 * @property {"pin_list"} kind
 * @property {SettingSpec[]} fields
 *   The fields of every pin.
 */

/**
 * A kind this build does not know, from a newer allotd.
 *
 * @typedef {object} SettingControlUnknown
 * @property {"unknown"} kind
 */

/**
 * One setting: a key of `config.toml`, or a field of a table row or rule.
 *
 * @typedef {object} SettingSpec
 * @property {boolean} advanced
 *   Whether the setting is rarely changed and shows last on its page, under Advanced.
 * @property {SettingControl} control
 *   How the value is edited, with its default and range.
 * @property {string} help
 *   One or two plain sentences. Panels show the key after them.
 * @property {string} key
 *   The TOML key: a dotted path such as `admission.headroom_pct` for a setting on a page,
 *   or the key inside a row, such as `cores`, for a field of a table or rule.
 * @property {string} label
 *   A noun phrase in sentence case; a switch's label describes the on state.
 * @property {boolean} needs_restart
 *   Whether a change takes effect only once allotd restarts.
 * @property {Platform[]} platforms
 *   The operating systems whose panels show the setting; empty means every one.
 * @property {Requirement | null} requires
 *   A switch that must be on for this setting to act; panels disable it while it is off.
 */

/**
 * The value of one setting on a page, keyed like the spec, in the kind its control edits.
 *
 * The tags end in `_value`, so the panels' generated types never share a name with
 * `SettingControl`'s: System.Text.Json's source generator warns on a repeated type name.
 * Generated clients read a kind they do not know as `unknown`, so a later allotd can add
 * kinds that older panels skip.
 *
 * @typedef {(
 *   | SettingValueSwitchValue
 *   | SettingValueNumberValue
 *   | SettingValueListValue
 *   | SettingValueRulesValue
 *   | SettingValueRowsValue
 *   | SettingValuePinsValue
 *   | SettingValueUnknown
 * )} SettingValue
 */

/**
 * The state of a switch.
 *
 * @typedef {object} SettingValueSwitchValue
 * @property {"switch_value"} kind
 * @property {string} key
 *   The setting's key.
 * @property {boolean} value
 *   Whether it is on.
 */

/**
 * A number, in the unit of its setting.
 *
 * @typedef {object} SettingValueNumberValue
 * @property {"number_value"} kind
 * @property {string} key
 *   The setting's key.
 * @property {number} value
 *   The value.
 */

/**
 * A list of strings, such as `classifier.light_flags`.
 *
 * @typedef {object} SettingValueListValue
 * @property {"list_value"} kind
 * @property {string} key
 *   The setting's key.
 * @property {string[]} value
 *   The entries, in file order.
 */

/**
 * The heavy-command rules.
 *
 * @typedef {object} SettingValueRulesValue
 * @property {"rules_value"} kind
 * @property {string} key
 *   The setting's key, `classifier.rules`.
 * @property {HeavyRule[]} value
 *   The rules, in matching order.
 */

/**
 * Every row of a size table, built-in rows included.
 *
 * @typedef {object} SettingValueRowsValue
 * @property {"rows_value"} kind
 * @property {string} key
 *   The table's key, `classes` or `presets`.
 * @property {SizeRow[]} value
 *   The rows: classes in class order, presets by name.
 */

/**
 * The pinned jobs.
 *
 * @typedef {object} SettingValuePinsValue
 * @property {"pins_value"} kind
 * @property {string} key
 *   The setting's key, `resize.pins`.
 * @property {ResizePin[]} value
 *   The pins, in file order.
 */

/**
 * A kind this build does not know, from a newer allotd.
 *
 * @typedef {object} SettingValueUnknown
 * @property {"unknown"} kind
 */

/**
 * A titled group of settings on a page.
 *
 * @typedef {object} SettingsGroupSpec
 * @property {string} id
 *   Stable identifier, unique on its page, such as `learn`.
 * @property {string} label
 *   The group's title.
 * @property {SettingSpec[]} settings
 *   The settings, in group order.
 */

/**
 * A page of the Settings window.
 *
 * @typedef {object} SettingsPageSpec
 * @property {SettingsGroupSpec[]} groups
 *   The groups, in page order.
 * @property {string} id
 *   Stable identifier, such as `admission`.
 * @property {string | null} intro
 *   A sentence under the title, if the page has one.
 * @property {string} label
 *   The page's title.
 */

/**
 * The shell a command line is written for. Quoting and escapes differ between them.
 *
 * - `bash`: bash and other POSIX shells: `\` escapes.
 * - `powershell`: PowerShell, also used for `cmd /c` scripts: `` ` `` escapes and `\` is literal.
 *
 * @typedef {"bash" | "powershell"} Shell
 */

/**
 * What fits of one class or preset.
 *
 * @typedef {object} SizeFit
 * @property {Fits} idle
 *   With every lease ended; load outside leases stays.
 * @property {number} min_cores
 *   The fewest cores a job of it starts with.
 * @property {number | null} min_ram_mb
 *   The least RAM a job of it starts with; `null` when it waits for all its RAM.
 * @property {string} name
 *   The class's key, such as `cpu_heavy`, or the preset's name.
 * @property {Fits} now
 *   Beside the active leases and the load right now.
 */

/**
 * A class or preset with its values.
 *
 * @typedef {object} SizeRow
 * @property {number | null} min_cores
 *   The fewest cores a lease of it may start with; `null` while it is automatic.
 * @property {number | null} min_ram_mb
 *   The least RAM a lease of it may start with; `null` while its RAM fits whole.
 * @property {string} name
 *   The row's key in the file, such as `cpu_heavy` or a preset's name.
 * @property {JobProfile} profile
 *   What a lease of it asks for.
 */

/**
 * A built-in row of a size table.
 *
 * @typedef {object} SizeRowSpec
 * @property {JobProfile} default
 *   The row's values while the file does not change them.
 * @property {number | null} default_min_cores
 *   The row's minimum cores while the file names none; `null` follows the field's
 *   automatic rule.
 * @property {string} label
 *   The row as the panel shows it.
 * @property {string} name
 *   The row's key in the file, such as `cpu_heavy`.
 */

/**
 * Where the stop came from.
 *
 * - `cli`: `allot daemon stop`.
 * - `panel`: Stop service in a panel.
 *
 * @typedef {"cli" | "panel"} StoppedBy
 */

/**
 * One registered Claude session.
 *
 * @typedef {object} UiSession
 * @property {string | null} cwd
 *   Working directory of the session's most recent lease, which names its project; `null`
 *   when no lease gave one.
 * @property {boolean} cwd_openable
 *   Whether `UiSession::cwd` is a whole path the panel may open: `false` when it is
 *   missing or empty, when allotd clipped it, and from allotd builds before panels opened it.
 *   Whether the folder still exists is only known when it is opened.
 * @property {MeasurementGap[]} gaps
 *   Why the session's usage may be missing load; empty when the measurement is complete.
 * @property {string} session
 *   Session ID.
 * @property {SessionNotice | null} unleased
 *   The unleased-load notice of the session's ongoing episode: raised, and the session has
 *   neither taken an active lease nor stayed below the threshold for the hold time since.
 *   `null` otherwise, and from allotd builds before panels showed it.
 * @property {ResourceUsage} usage
 *   Live usage of the session's whole process subtree.
 */

/**
 * A process in a killed tree that is still running.
 *
 * @typedef {object} UnkilledProcess
 * @property {string} name
 *   Executable name, for example `claude.exe`.
 * @property {number} pid
 *   Process ID.
 * @property {string} reason
 *   Why it is still running.
 */

/**
 * Heavy work a session ran with no active lease.
 *
 * @typedef {object} UnleasedLoad
 * @property {JobProcess | null} busiest
 *   The session's busiest process when the notice was raised, or `null` when the sample
 *   showed none.
 * @property {number} cores
 *   The session's average load from `since_ms` until the notice was raised, in logical
 *   cores.
 * @property {number} since_ms
 *   When the session became busy, or when its last active lease ended if that was later.
 *   Milliseconds since the Unix epoch.
 */

/**
 * Where the update stands.
 *
 * - `unchecked`: No check has finished since allotd first ran, so nothing is known about newer releases.
 * - `checking`: A check is running now.
 * - `up_to_date`: The installed version is the newest release the last check found.
 * - `available`: A newer release is out; `latest` and `release_url` name it.
 * - `installing`: `allot update` is installing `latest`.
 * - `check_failed`: The last check could not tell whether a newer release exists; `reason` says why.
 * - `install_failed`: The last install did not finish; `reason` says why. `latest` still names the newer
 *   release, so a panel can offer to try again.
 * - `disabled`: The user turned checking off, so nothing contacts github.com.
 *
 * @typedef {(
 *   | "unchecked"
 *   | "checking"
 *   | "up_to_date"
 *   | "available"
 *   | "installing"
 *   | "check_failed"
 *   | "install_failed"
 *   | "disabled"
 * )} UpdateState
 */

/**
 * What `GET /ui/state` says about updates, in its `update` field.
 *
 * @typedef {object} UpdateStatus
 * @property {string | null} announce
 *   The release no panel has announced yet, so one panel raises the one notification per
 *   version and then tells allotd with `POST /update/announced`; `null` once a notice went
 *   out for the newest release, and in every state but `available`.
 * @property {number | null} checked_at_ms
 *   When the last check finished, successful or not, in milliseconds since the Unix epoch;
 *   `null` before the first.
 * @property {string} installed
 *   Version of the running allotd, for example `0.6.1`.
 * @property {string | null} latest
 *   The newest release any check has found, without the leading `v`; `null` until one has.
 *   A failed check keeps it, so a panel goes on offering the update it knew of.
 * @property {string[]} notes
 *   Lines for a panel to show under its banner as given, for example that a panel loads its
 *   new version at the next login. `allot update` writes them; empty when there is nothing to
 *   say.
 * @property {string | null} reason
 *   Why the last check or install failed; `null` in every other state.
 * @property {string | null} release_url
 *   The page of `latest` on GitHub.
 * @property {UpdateState} state
 *   What the update is doing or has found.
 */

/**
 * The admission engine's answer. Response of `POST /can-fit`.
 *
 * @typedef {object} Verdict
 * @property {BenchmarkProgress | null} benchmark
 *   Where a benchmark at the head of the queue stands; `null` for other requests.
 * @property {boolean} fits
 *   Whether the job could start now.
 * @property {string[]} reasons
 *   Human-readable explanations, one per limiting or notable factor.
 * @property {number | null} wait_estimate_secs
 *   Expected wait before the job fits, when the daemon can estimate it.
 */

/**
 * How a value is checked: a primitive or definition `type`, or an `array` of items, with
 * whether it may be `null` and, for an optional field, the value a missing field takes.
 *
 * @typedef {({ type: string } | { array: ValueSpec }) & FieldOptions} ValueSpec
 */

/**
 * @typedef {object} FieldOptions
 * @property {boolean} [nullable]
 * @property {null | boolean | string | never[]} [absent]
 */

/** @typedef {{ fields: Readonly<Record<string, ValueSpec>> }} RecordSpec */

/**
 * @typedef {(
 *   | RecordSpec
 *   | { values: readonly string[], open?: boolean }
 *   | { tag: string, variants: Readonly<Record<string, RecordSpec>>, open?: boolean }
 * )} DefinitionSpec
 */

/** @type {Readonly<Record<string, DefinitionSpec>>} */
const TYPES = {
  UiState: {
    fields: {
      active: { array: { type: "ActiveJob" } },
      ended: { array: { type: "EndedLease" }, absent: [] },
      first_session_at_ms: { type: "int64", nullable: true, absent: null },
      generated_at_ms: { type: "int64" },
      meters: { type: "Meters" },
      notices: { array: { type: "Notice" } },
      queue: { array: { type: "QueuedJob" } },
      recent: { array: { type: "RecentRun" } },
      service: { type: "HealthResponse" },
      session_notices: { array: { type: "SessionNotice" }, absent: [] },
      sessions: { array: { type: "UiSession" } },
      update: { type: "UpdateStatus", nullable: true, absent: null },
    },
  },
  KillResponse: {
    fields: {
      failed: { array: { type: "UnkilledProcess" } },
      lease: { type: "Lease" },
      spared: { array: { type: "UnkilledProcess" } },
      terminated: { array: { type: "KilledProcess" } },
      untouched_reason: { type: "string", nullable: true, absent: null },
    },
  },
  RemoveResponse: {
    fields: {
      lease: { type: "Lease" },
    },
  },
  AnswerRequest: {
    fields: {
      answer: { type: "ResizeAnswer" },
      cores: { type: "float", nullable: true, absent: null },
      ram_mb: { type: "uint64", nullable: true, absent: null },
    },
  },
  AnswerResponse: {
    fields: {
      lease: { type: "Lease" },
      pin: { type: "ResizePin", nullable: true, absent: null },
      resize: { type: "LeaseResize", nullable: true, absent: null },
    },
  },
  SettingsSpec: {
    fields: {
      pages: { array: { type: "SettingsPageSpec" } },
    },
  },
  StopRecord: {
    fields: {
      by: { type: "StoppedBy" },
      stopped_at_ms: { type: "int64" },
    },
  },
  SettingsState: {
    fields: {
      file_error: { type: "string", nullable: true, absent: null },
      listening_port: { type: "uint32" },
      pending_restart: { array: { type: "string" } },
      revision: { type: "string" },
      spec: { type: "SettingsSpec" },
      values: { array: { type: "SettingValue" } },
    },
  },
  SettingsPatch: {
    fields: {
      changes: { array: { type: "Change" } },
      revision: { type: "string" },
    },
  },
  PreviewRequest: {
    fields: {
      changes: { array: { type: "Change" }, absent: [] },
    },
  },
  FitPreview: {
    fields: {
      classes: { array: { type: "SizeFit" } },
      cpu_busy_pct: { type: "float" },
      kept_free: { type: "KeptFree" },
      presets: { array: { type: "SizeFit" } },
    },
  },
  ClassifyRequest: {
    fields: {
      changes: { array: { type: "Change" }, absent: [] },
      line: { type: "string" },
      shell: { type: "Shell", absent: "bash" },
    },
  },
  CommandTest: {
    fields: {
      commands: { array: { type: "CommandResult" } },
      lease: { type: "ClassSize", nullable: true, absent: null },
    },
  },
  SettingsRefusal: {
    fields: {
      message: { type: "string" },
      problems: { array: { type: "FieldError" } },
      revision: { type: "string", nullable: true, absent: null },
    },
  },
  ShutdownRequest: {
    fields: {
      by: { type: "StoppedBy" },
    },
  },
  AnnounceRequest: {
    fields: {
      version: { type: "string" },
    },
  },
  Accuracy: { values: ["exact", "estimated", "unavailable"] },
  ActiveJob: {
    fields: {
      host_chain: { array: { type: "HostProcess" }, absent: [] },
      lease: { type: "Lease" },
      memory: { type: "LeaseMemory", nullable: true, absent: null },
      process: { type: "JobProcess", nullable: true, absent: null },
      quiet_at_start: { type: "boolean", nullable: true, absent: null },
    },
  },
  AutomaticCall: {
    fields: {
      agent_id: { type: "string", nullable: true, absent: null },
      background_task_id: { type: "string", nullable: true, absent: null },
      tool_use_id: { type: "string" },
    },
  },
  BenchmarkProgress: {
    tag: "phase",
    variants: {
      draining: {
        fields: {
          active_leases: { type: "uint32" },
        },
      },
      measuring: {
        fields: {
          cpu_avg_pct: { type: "float" },
          gpu_avg_pct: { type: "float" },
          measured_secs: { type: "uint64" },
          needed_secs: { type: "uint64" },
        },
      },
      noisy: {
        fields: {
          cpu_avg_pct: { type: "float" },
          cpu_limit_pct: { type: "float" },
          gpu_avg_pct: { type: "float" },
          gpu_limit_pct: { type: "float" },
          grant_anyway_in_secs: { type: "uint64" },
        },
      },
    },
  },
  Bound: {
    fields: {
      exclusive: { type: "boolean" },
      value: { type: "double" },
    },
  },
  BoundProcess: {
    fields: {
      pid: { type: "uint32" },
      start_time: { type: "uint64" },
    },
  },
  Change: {
    tag: "kind",
    variants: {
      set_switch: {
        fields: {
          key: { type: "string" },
          value: { type: "boolean" },
        },
      },
      set_number: {
        fields: {
          key: { type: "string" },
          value: { type: "double" },
        },
      },
      set_list: {
        fields: {
          key: { type: "string" },
          value: { array: { type: "string" } },
        },
      },
      set_rules: {
        fields: {
          rules: { array: { type: "HeavyRule" } },
        },
      },
      set_pins: {
        fields: {
          pins: { array: { type: "ResizePin" } },
        },
      },
      set_row: {
        fields: {
          min_cores: { type: "float", nullable: true, absent: null },
          min_ram_mb: { type: "uint64", nullable: true, absent: null },
          name: { type: "string" },
          profile: { type: "JobProfile" },
          table: { type: "string" },
        },
      },
      reset_row: {
        fields: {
          name: { type: "string" },
          table: { type: "string" },
        },
      },
      reset: {
        fields: {
          key: { type: "string" },
        },
      },
    },
  },
  ChoiceOption: {
    fields: {
      label: { type: "string" },
      value: { type: "string" },
    },
  },
  ClassSize: {
    fields: {
      class: { type: "JobClass" },
      min_cores: { type: "float" },
      profile: { type: "JobProfile" },
    },
  },
  CommandKind: { values: ["heavy", "print_only", "not_heavy"] },
  CommandResult: {
    fields: {
      command: { type: "string" },
      flag: { type: "string", nullable: true, absent: null },
      kind: { type: "CommandKind" },
      rule_index: { type: "uint32", nullable: true, absent: null },
      size: { type: "ClassSize", nullable: true, absent: null },
    },
  },
  CpuMeter: {
    fields: {
      history_pct: { array: { type: "float" } },
      logical_cores: { type: "uint32" },
      reserved_cores: { type: "float" },
      usage_pct: { type: "float" },
    },
  },
  DriveUsage: {
    fields: {
      name: { type: "string" },
      read_bytes_per_sec: { type: "uint64" },
      total_mb: { type: "uint64" },
      used_mb: { type: "uint64" },
      write_bytes_per_sec: { type: "uint64" },
    },
  },
  EndCause: { values: ["released", "expired", "killed", "removed"] },
  EndedLease: {
    fields: {
      cause: { type: "EndCause" },
      command: { type: "string" },
      ended_at_ms: { type: "int64" },
      granted_at_ms: { type: "int64", nullable: true, absent: null },
      lease_id: { type: "int64" },
      reason: { type: "string" },
      session: { type: "string" },
    },
  },
  EnforcedLimits: {
    fields: {
      cpu_cores: { type: "float", nullable: true, absent: null },
      memory_high_mb: { type: "uint64", nullable: true, absent: null },
      memory_max_mb: { type: "uint64", nullable: true, absent: null },
    },
  },
  FieldError: {
    fields: {
      key: { type: "string" },
      message: { type: "string" },
    },
  },
  Fits: {
    fields: {
      full: { type: "uint32" },
      more: { type: "boolean" },
      shrunk: { type: "uint32" },
    },
  },
  GapCause: { values: ["no_holder_job", "left_job", "launcher"], open: true },
  GpuMeter: {
    fields: {
      busiest_pct: { type: "float" },
      name: { type: "string" },
      process_load: { type: "Accuracy", absent: "exact" },
      reserved_pct: { type: "float" },
      reserved_vram_mb: { type: "uint64" },
      unified_memory: { type: "boolean", absent: false },
      vram_total_mb: { type: "uint64", nullable: true, absent: null },
      vram_used_mb: { type: "uint64" },
    },
  },
  HealthResponse: {
    fields: {
      config_error: { type: "string", nullable: true, absent: null },
      pid: { type: "uint32" },
      uptime_secs: { type: "uint64" },
      version: { type: "string" },
    },
  },
  HeavyRule: {
    fields: {
      args: { array: { type: "string" }, absent: [] },
      class: { type: "JobClass" },
      program: { type: "string" },
    },
  },
  Holder: {
    fields: {
      pid: { type: "uint32" },
      pid_start_time: { type: "uint64" },
      session: { type: "string" },
    },
  },
  HostProcess: {
    fields: {
      exe: { type: "string", nullable: true, absent: null },
      name: { type: "string" },
      pid: { type: "uint32" },
      start_time: { type: "uint64" },
    },
  },
  IsolationKind: { values: ["cgroup", "tree"] },
  JobClass: { values: ["light", "cpu_heavy", "gpu_heavy", "mixed"] },
  JobProcess: {
    fields: {
      bound: { type: "boolean" },
      exe: { type: "string", nullable: true, absent: null },
      name: { type: "string" },
      pid: { type: "uint32" },
    },
  },
  JobProfile: {
    fields: {
      cores: { type: "float" },
      est_secs: { type: "uint64" },
      gpu_pct: { type: "float" },
      ram_mb: { type: "uint64" },
      vram_mb: { type: "uint64" },
    },
  },
  KeptFree: {
    fields: {
      cores: { type: "double" },
      gpu_pct: { type: "double", nullable: true, absent: null },
      ram_mb: { type: "double" },
      total_cores: { type: "uint32" },
      total_ram_mb: { type: "uint64" },
      total_vram_mb: { type: "uint64", nullable: true, absent: null },
      vram_mb: { type: "double", nullable: true, absent: null },
    },
  },
  KilledProcess: {
    fields: {
      name: { type: "string" },
      pid: { type: "uint32" },
    },
  },
  Lease: {
    fields: {
      asked_cores: { type: "float", nullable: true, absent: null },
      asked_ram_mb: { type: "uint64", nullable: true, absent: null },
      automatic: { type: "AutomaticCall", nullable: true, absent: null },
      bindings: { array: { type: "LeaseBinding" }, absent: [] },
      class: { type: "JobClass", nullable: true, absent: null },
      cwd: { type: "string", absent: "" },
      declared_cores: { type: "float", nullable: true, absent: null },
      end_cause: { type: "EndCause", nullable: true, absent: null },
      ended_at_ms: { type: "int64", nullable: true, absent: null },
      expires_at_ms: { type: "int64" },
      granted_at_ms: { type: "int64", nullable: true, absent: null },
      holder: { type: "Holder" },
      id: { type: "int64" },
      isolation: { type: "LeaseIsolation", nullable: true, absent: null },
      kind: { type: "LeaseKind" },
      label: { type: "string" },
      min_cores: { type: "float", nullable: true, absent: null },
      min_ram_mb: { type: "uint64", nullable: true, absent: null },
      profile: { type: "JobProfile" },
      requested_at_ms: { type: "int64" },
      resize_hold: { type: "ResizeHold", nullable: true, absent: null },
      resizes: { array: { type: "LeaseResize" }, absent: [] },
      state: { type: "LeaseState" },
    },
  },
  LeaseBinding: {
    fields: {
      bound_at_ms: { type: "int64" },
      guard: { type: "boolean", absent: false },
      root: { type: "BoundProcess", nullable: true, absent: null },
      tool_use_id: { type: "string" },
    },
  },
  LeaseIsolation: {
    fields: {
      kind: { type: "IsolationKind" },
      limits: { type: "EnforcedLimits" },
      scope: { type: "string", nullable: true, absent: null },
    },
  },
  LeaseKind: { values: ["normal", "benchmark_exclusive"] },
  LeaseMemory: {
    fields: {
      complete: { type: "boolean" },
      current_mb: { type: "uint64" },
      peak_mb: { type: "uint64" },
      whole_session: { type: "boolean" },
    },
  },
  LeaseResize: {
    fields: {
      at_ms: { type: "int64" },
      cause: { type: "ResizeCause" },
      from_cores: { type: "float" },
      from_ram_mb: { type: "uint64", nullable: true, absent: null },
      measured_cores: { type: "float", nullable: true, absent: null },
      measured_ram_mb: { type: "uint64", nullable: true, absent: null },
      to_cores: { type: "float" },
      to_ram_mb: { type: "uint64", nullable: true, absent: null },
    },
  },
  LeaseState: { values: ["queued", "active", "released", "expired"] },
  MeasurementGap: {
    fields: {
      cause: { type: "GapCause" },
      name: { type: "string", nullable: true, absent: null },
      pid: { type: "uint32", nullable: true, absent: null },
    },
  },
  Meters: {
    fields: {
      cpu: { type: "CpuMeter" },
      drives: { array: { type: "DriveUsage" } },
      gpus: { array: { type: "GpuMeter" } },
      headroom_pct: { type: "float" },
      ram: { type: "RamMeter" },
    },
  },
  NoiseReport: {
    fields: {
      avg_cpu_pct: { type: "float" },
      avg_gpu_pct: { type: "float" },
      peak_cpu_pct: { type: "float" },
      peak_gpu_pct: { type: "float" },
      quiet_at_start: { type: "boolean" },
    },
  },
  Notice: {
    fields: {
      cause: { type: "EndCause" },
      command: { type: "string" },
      delivered_at_ms: { type: "int64", nullable: true, absent: null },
      ended_at_ms: { type: "int64" },
      lease_id: { type: "int64" },
      session: { type: "string" },
      tool_use_id: { type: "string", nullable: true, absent: null },
    },
  },
  NoticeKind: { values: ["killed", "removed", "unleased_load", "resized"], open: true },
  NoticeLease: {
    fields: {
      command: { type: "string" },
      lease_id: { type: "int64" },
      tool_use_id: { type: "string", nullable: true, absent: null },
    },
  },
  OffSwitch: {
    fields: {
      help: { type: "string" },
      label: { type: "string" },
      value: { type: "double" },
    },
  },
  Platform: { values: ["windows", "macos", "linux"] },
  Quantity: { values: ["percent", "runs", "days", "seconds", "cores", "megabytes", "port"] },
  QueuedJob: {
    fields: {
      lease: { type: "Lease" },
      position: { type: "uint32" },
      verdict: { type: "Verdict" },
    },
  },
  RamMeter: {
    fields: {
      reserved_mb: { type: "uint64" },
      total_mb: { type: "uint64" },
      used_mb: { type: "uint64" },
    },
  },
  RecentRun: {
    fields: {
      command: { type: "string" },
      cwd: { type: "string" },
      cwd_openable: { type: "boolean", absent: false },
      declared: { type: "JobProfile" },
      end_cause: { type: "EndCause", nullable: true, absent: null },
      ended_at_ms: { type: "int64" },
      lease_id: { type: "int64", nullable: true, absent: null },
      noise: { type: "NoiseReport", nullable: true, absent: null },
      session: { type: "string", nullable: true, absent: null },
      started_at_ms: { type: "int64" },
      stats: { type: "RunStats", nullable: true, absent: null },
    },
  },
  Requirement: {
    fields: {
      key: { type: "string" },
      note: { type: "string" },
    },
  },
  ResizeAnswer: { values: ["more", "keep", "pin"] },
  ResizeCause: { values: ["measured_below", "measured_above", "asked_more", "kept", "pinned"], open: true },
  ResizeHold: { values: ["held", "pinned"], open: true },
  ResizePin: {
    fields: {
      cores: { type: "float" },
      job: { type: "string" },
      ram_mb: { type: "uint64", nullable: true, absent: null },
    },
  },
  ResourceUsage: {
    fields: {
      cores: { type: "float" },
      gpu_pct: { type: "float" },
      ram_mb: { type: "uint64" },
      vram_mb: { type: "uint64" },
    },
  },
  RowName: {
    fields: {
      help: { type: "string" },
      label: { type: "string" },
      pattern: { type: "string" },
    },
  },
  RunStats: {
    fields: {
      max: { type: "JobProfile" },
      median: { type: "JobProfile" },
      p90: { type: "JobProfile" },
      runs: { type: "uint32" },
    },
  },
  SessionNotice: {
    fields: {
      at_ms: { type: "int64" },
      delivered_at_ms: { type: "int64", nullable: true, absent: null },
      id: { type: "int64" },
      kind: { type: "NoticeKind" },
      lease: { type: "NoticeLease", nullable: true, absent: null },
      load: { type: "UnleasedLoad", nullable: true, absent: null },
      resize: { type: "LeaseResize", nullable: true, absent: null },
      session: { type: "string" },
    },
  },
  SettingControl: {
    tag: "kind",
    variants: {
      switch: {
        fields: {
          default: { type: "boolean" },
        },
      },
      number: {
        fields: {
          automatic: { type: "string", nullable: true, absent: null },
          default: { type: "double", nullable: true, absent: null },
          integer: { type: "boolean" },
          max: { type: "Bound", nullable: true, absent: null },
          max_key: { type: "string", nullable: true, absent: null },
          min: { type: "Bound", nullable: true, absent: null },
          min_key: { type: "string", nullable: true, absent: null },
          off: { type: "OffSwitch", nullable: true, absent: null },
          quantity: { type: "Quantity" },
        },
      },
      text: {
        fields: {
          pattern: { type: "string", nullable: true, absent: null },
        },
      },
      choice: {
        fields: {
          default: { type: "string", nullable: true, absent: null },
          options: { array: { type: "ChoiceOption" } },
        },
      },
      string_list: {
        fields: {
          default: { array: { type: "string" } },
        },
      },
      size_table: {
        fields: {
          added_fields: { array: { type: "SettingSpec" }, absent: [] },
          fields: { array: { type: "SettingSpec" } },
          new_row_name: { type: "RowName", nullable: true, absent: null },
          rows: { array: { type: "SizeRowSpec" } },
        },
      },
      rule_list: {
        fields: {
          default: { array: { type: "HeavyRule" } },
          fields: { array: { type: "SettingSpec" } },
        },
      },
      pin_list: {
        fields: {
          fields: { array: { type: "SettingSpec" } },
        },
      },
    },
    open: true,
  },
  SettingSpec: {
    fields: {
      advanced: { type: "boolean" },
      control: { type: "SettingControl" },
      help: { type: "string" },
      key: { type: "string" },
      label: { type: "string" },
      needs_restart: { type: "boolean" },
      platforms: { array: { type: "Platform" } },
      requires: { type: "Requirement", nullable: true, absent: null },
    },
  },
  SettingValue: {
    tag: "kind",
    variants: {
      switch_value: {
        fields: {
          key: { type: "string" },
          value: { type: "boolean" },
        },
      },
      number_value: {
        fields: {
          key: { type: "string" },
          value: { type: "double" },
        },
      },
      list_value: {
        fields: {
          key: { type: "string" },
          value: { array: { type: "string" } },
        },
      },
      rules_value: {
        fields: {
          key: { type: "string" },
          value: { array: { type: "HeavyRule" } },
        },
      },
      rows_value: {
        fields: {
          key: { type: "string" },
          value: { array: { type: "SizeRow" } },
        },
      },
      pins_value: {
        fields: {
          key: { type: "string" },
          value: { array: { type: "ResizePin" } },
        },
      },
    },
    open: true,
  },
  SettingsGroupSpec: {
    fields: {
      id: { type: "string" },
      label: { type: "string" },
      settings: { array: { type: "SettingSpec" } },
    },
  },
  SettingsPageSpec: {
    fields: {
      groups: { array: { type: "SettingsGroupSpec" } },
      id: { type: "string" },
      intro: { type: "string", nullable: true, absent: null },
      label: { type: "string" },
    },
  },
  Shell: { values: ["bash", "powershell"] },
  SizeFit: {
    fields: {
      idle: { type: "Fits" },
      min_cores: { type: "float" },
      min_ram_mb: { type: "uint64", nullable: true, absent: null },
      name: { type: "string" },
      now: { type: "Fits" },
    },
  },
  SizeRow: {
    fields: {
      min_cores: { type: "float", nullable: true, absent: null },
      min_ram_mb: { type: "uint64", nullable: true, absent: null },
      name: { type: "string" },
      profile: { type: "JobProfile" },
    },
  },
  SizeRowSpec: {
    fields: {
      default: { type: "JobProfile" },
      default_min_cores: { type: "float", nullable: true, absent: null },
      label: { type: "string" },
      name: { type: "string" },
    },
  },
  StoppedBy: { values: ["cli", "panel"] },
  UiSession: {
    fields: {
      cwd: { type: "string", nullable: true, absent: null },
      cwd_openable: { type: "boolean", absent: false },
      gaps: { array: { type: "MeasurementGap" }, absent: [] },
      session: { type: "string" },
      unleased: { type: "SessionNotice", nullable: true, absent: null },
      usage: { type: "ResourceUsage" },
    },
  },
  UnkilledProcess: {
    fields: {
      name: { type: "string" },
      pid: { type: "uint32" },
      reason: { type: "string" },
    },
  },
  UnleasedLoad: {
    fields: {
      busiest: { type: "JobProcess", nullable: true, absent: null },
      cores: { type: "float" },
      since_ms: { type: "int64" },
    },
  },
  UpdateState: { values: ["unchecked", "checking", "up_to_date", "available", "installing", "check_failed", "install_failed", "disabled"] },
  UpdateStatus: {
    fields: {
      announce: { type: "string", nullable: true, absent: null },
      checked_at_ms: { type: "int64", nullable: true, absent: null },
      installed: { type: "string" },
      latest: { type: "string", nullable: true, absent: null },
      notes: { array: { type: "string" } },
      reason: { type: "string", nullable: true, absent: null },
      release_url: { type: "string", nullable: true, absent: null },
      state: { type: "UpdateState" },
    },
  },
  Verdict: {
    fields: {
      benchmark: { type: "BenchmarkProgress", nullable: true, absent: null },
      fits: { type: "boolean" },
      reasons: { array: { type: "string" } },
      wait_estimate_secs: { type: "uint64", nullable: true, absent: null },
    },
  },
};

/** Thrown when a value does not match the contract; the message starts with its path. */
export class ContractError extends Error {
  /**
   * @param {string} path
   * @param {string} problem
   */
  constructor(path, problem) {
    super(`${path}: ${problem}`);
    this.name = "ContractError";
    this.path = path;
  }
}

/** @type {Readonly<Record<"int64" | "uint64" | "uint32", readonly [number, number]>>} */
const INTEGER_RANGES = {
  int64: [-Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER],
  uint64: [0, Number.MAX_SAFE_INTEGER],
  uint32: [0, 4294967295],
};

/**
 * @param {object} object
 * @param {string} key
 * @returns {boolean}
 */
function hasOwn(object, key) {
  return Object.prototype.hasOwnProperty.call(object, key);
}

/**
 * The value under `key`, unless `key` is missing or only inherited, such as `constructor`.
 *
 * @template T
 * @param {Readonly<Record<string, T>>} record
 * @param {string} key
 * @returns {T | undefined}
 */
function own(record, key) {
  return hasOwn(record, key) ? record[key] : undefined;
}

/**
 * @param {unknown} value
 * @param {ValueSpec} spec
 * @param {string} path
 * @returns {unknown}
 */
function decodeValue(value, spec, path) {
  if (value === null && spec.nullable) {
    return null;
  }
  if ("array" in spec) {
    if (!Array.isArray(value)) {
      throw new ContractError(path, "expected an array");
    }
    const item = spec.array;
    return value.map((element, index) => decodeValue(element, item, `${path}[${index}]`));
  }
  return decodeType(value, spec.type, path);
}

/**
 * @param {unknown} value
 * @param {string} type
 * @param {string} path
 * @returns {unknown}
 */
function decodeType(value, type, path) {
  switch (type) {
    case "boolean":
    case "string":
      if (typeof value !== type) {
        throw new ContractError(path, `expected a ${type}`);
      }
      return value;
    case "int64":
    case "uint64":
    case "uint32": {
      const [minimum, maximum] = INTEGER_RANGES[type];
      if (
        typeof value !== "number" ||
        !Number.isInteger(value) ||
        value < minimum ||
        value > maximum
      ) {
        throw new ContractError(path, `expected an integer from ${minimum} to ${maximum}`);
      }
      return value;
    }
    case "float":
    case "double":
      if (typeof value !== "number" || !isFinite(value)) {
        throw new ContractError(path, "expected a number");
      }
      return value;
    default: {
      const definition = own(TYPES, type);
      if (definition === undefined) {
        throw new ContractError(path, `no type ${type} in the contract`);
      }
      return decodeDefinition(value, definition, path);
    }
  }
}

/**
 * @param {unknown} value
 * @param {DefinitionSpec} definition
 * @param {string} path
 * @returns {unknown}
 */
function decodeDefinition(value, definition, path) {
  if ("values" in definition) {
    if (typeof value === "string" && definition.values.indexOf(value) >= 0) {
      return value;
    }
    // An open enum reads a value from a newer allotd as "unknown" instead of failing the body.
    if (typeof value === "string" && definition.open === true) {
      return "unknown";
    }
    throw new ContractError(path, `unknown value ${JSON.stringify(value)}`);
  }
  const object = decodeObject(value, path);
  if ("tag" in definition) {
    const tag = object[definition.tag];
    const variant = typeof tag === "string" ? own(definition.variants, tag) : undefined;
    // An open union reads a kind from a newer allotd as "unknown", with no fields.
    if (variant === undefined && typeof tag === "string" && definition.open === true) {
      /** @type {Record<string, unknown>} */
      const unknown = {};
      unknown[definition.tag] = "unknown";
      return unknown;
    }
    if (variant === undefined) {
      throw new ContractError(
        `${path}.${definition.tag}`,
        `unknown variant ${JSON.stringify(tag)}`,
      );
    }
    /** @type {Record<string, unknown>} */
    const decoded = {};
    decoded[definition.tag] = tag;
    return Object.assign(decoded, decodeFields(object, variant, path));
  }
  return decodeFields(object, definition, path);
}

/**
 * @param {unknown} value
 * @param {string} path
 * @returns {Record<string, unknown>}
 */
function decodeObject(value, path) {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new ContractError(path, "expected an object");
  }
  return /** @type {Record<string, unknown>} */ (value);
}

/**
 * @param {Record<string, unknown>} object
 * @param {RecordSpec} record
 * @param {string} path
 * @returns {Record<string, unknown>}
 */
function decodeFields(object, record, path) {
  /** @type {Record<string, unknown>} */
  const decoded = {};
  for (const name of Object.keys(record.fields)) {
    // Object.keys lists only names the record has.
    const spec = /** @type {ValueSpec} */ (record.fields[name]);
    const fieldPath = `${path}.${name}`;
    if (hasOwn(object, name)) {
      decoded[name] = decodeValue(object[name], spec, fieldPath);
    } else if ("absent" in spec) {
      decoded[name] = Array.isArray(spec.absent) ? [] : spec.absent;
    } else {
      throw new ContractError(fieldPath, "missing");
    }
  }
  return decoded;
}

/**
 * Decodes a parsed `UiState` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {UiState}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeUiState(json) {
  return /** @type {UiState} */ (decodeType(json, "UiState", "UiState"));
}

/**
 * Decodes a parsed `KillResponse` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {KillResponse}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeKillResponse(json) {
  return /** @type {KillResponse} */ (decodeType(json, "KillResponse", "KillResponse"));
}

/**
 * Decodes a parsed `RemoveResponse` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {RemoveResponse}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeRemoveResponse(json) {
  return /** @type {RemoveResponse} */ (decodeType(json, "RemoveResponse", "RemoveResponse"));
}

/**
 * Decodes a parsed `AnswerRequest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {AnswerRequest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeAnswerRequest(json) {
  return /** @type {AnswerRequest} */ (decodeType(json, "AnswerRequest", "AnswerRequest"));
}

/**
 * Decodes a parsed `AnswerResponse` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {AnswerResponse}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeAnswerResponse(json) {
  return /** @type {AnswerResponse} */ (decodeType(json, "AnswerResponse", "AnswerResponse"));
}

/**
 * Decodes a parsed `SettingsSpec` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {SettingsSpec}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeSettingsSpec(json) {
  return /** @type {SettingsSpec} */ (decodeType(json, "SettingsSpec", "SettingsSpec"));
}

/**
 * Decodes a parsed `StopRecord` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {StopRecord}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeStopRecord(json) {
  return /** @type {StopRecord} */ (decodeType(json, "StopRecord", "StopRecord"));
}

/**
 * Decodes a parsed `SettingsState` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {SettingsState}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeSettingsState(json) {
  return /** @type {SettingsState} */ (decodeType(json, "SettingsState", "SettingsState"));
}

/**
 * Decodes a parsed `SettingsPatch` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {SettingsPatch}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeSettingsPatch(json) {
  return /** @type {SettingsPatch} */ (decodeType(json, "SettingsPatch", "SettingsPatch"));
}

/**
 * Decodes a parsed `PreviewRequest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {PreviewRequest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodePreviewRequest(json) {
  return /** @type {PreviewRequest} */ (decodeType(json, "PreviewRequest", "PreviewRequest"));
}

/**
 * Decodes a parsed `FitPreview` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {FitPreview}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeFitPreview(json) {
  return /** @type {FitPreview} */ (decodeType(json, "FitPreview", "FitPreview"));
}

/**
 * Decodes a parsed `ClassifyRequest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {ClassifyRequest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeClassifyRequest(json) {
  return /** @type {ClassifyRequest} */ (decodeType(json, "ClassifyRequest", "ClassifyRequest"));
}

/**
 * Decodes a parsed `CommandTest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {CommandTest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeCommandTest(json) {
  return /** @type {CommandTest} */ (decodeType(json, "CommandTest", "CommandTest"));
}

/**
 * Decodes a parsed `SettingsRefusal` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {SettingsRefusal}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeSettingsRefusal(json) {
  return /** @type {SettingsRefusal} */ (decodeType(json, "SettingsRefusal", "SettingsRefusal"));
}

/**
 * Decodes a parsed `ShutdownRequest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {ShutdownRequest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeShutdownRequest(json) {
  return /** @type {ShutdownRequest} */ (decodeType(json, "ShutdownRequest", "ShutdownRequest"));
}

/**
 * Decodes a parsed `AnnounceRequest` body.
 *
 * @param {unknown} json The value `JSON.parse` returned.
 * @returns {AnnounceRequest}
 * @throws {ContractError} When the value does not match the contract.
 */
export function decodeAnnounceRequest(json) {
  return /** @type {AnnounceRequest} */ (decodeType(json, "AnnounceRequest", "AnnounceRequest"));
}
