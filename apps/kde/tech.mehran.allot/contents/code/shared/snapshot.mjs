// Generated from apps/gnome/allot@mehran.tech/lib/snapshot.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
import * as format from "./format.mjs";
import * as jobCard from "./job-card.mjs";
import { jobLinks } from "./job-links.mjs";
import * as unleasedText from "./unleased-text.mjs";
/** @import { HostProcess, Lease, UiSession, UiState } from "../contract.g.mjs" */
/** @import { ServiceStatus } from "./results.mjs" */
/** @import { JobCard } from "./job-card.mjs" */
/** @import { JobLinks, LinkState } from "./job-links.mjs" */
/** @import { AnswerView } from "./job-answers.mjs" */
/** @import { ShownJobs, StopView } from "./job-stops.mjs" */
/**
 * - `idle`: the dimmed mark.
 * - `busy`: the solid mark; a job runs, or a benchmark runs alone.
 * - `error`: the error icon; the service is not serving state.
 *
 * @typedef {"idle" | "busy" | "error"} HeaderGlyph
 */
/** @typedef {"benchmark" | "running" | "waiting"} JobGroupKind */
/**
 * Where the live benchmark stands, as the summary words it.
 *
 * - `draining`: queued while other leases finish, or queued behind other requests.
 * - `waiting-for-quiet`: the machine has drained and its background load is being measured.
 * - `running-alone`: granted; it has the machine to itself.
 *
 * @typedef {"draining" | "waiting-for-quiet" | "running-alone"} BenchmarkPhase
 */
/**
 * @typedef {object} PanelHeader
 * @property {HeaderGlyph} glyph
 * @property {string} summary
 */
/**
 * @typedef {object} SessionStrip
 * @property {string} shortId
 *   The session ID's first 8 characters.
 * @property {string} project
 *   The project folder name, or empty.
 * @property {string} projectPath
 *   The full working directory, for the project's tooltip.
 * @property {boolean} cwdOpenable
 *   The session's own folder can be opened: allotd sent its path whole. A path taken from the
 *   lease because the session has none is never opened.
 * @property {string} usage
 *   Live session usage, `also running` on a queued card of a session that runs a job, or
 *   empty when the session is not registered.
 * @property {string} gaps
 *   Why the session's usage may be missing load ({@link unleasedText.gaps}), shown as a
 *   warning glyph's tooltip; empty when the measurement is complete.
 */
/**
 * One card: an active lease, a queued request, or a benchmark that finished a moment ago.
 *
 * @typedef {object} JobRow
 * @property {number} id
 *   The lease ID; a finished benchmark keeps its lease's, so its card replaces the running one
 *   in place.
 * @property {string} command
 * @property {SessionStrip} session
 * @property {boolean} isQueued
 * @property {JobCard} card
 * @property {boolean} isEnding
 *   Stopped or removed in this popup and still showing its final state, or a finished
 *   benchmark; it no longer counts in the summary.
 * @property {HostProcess[]} hostChain
 *   The lease holder and its running ancestors, nearest first; empty for a queued or finished
 *   job.
 * @property {JobLinks} links
 *   Which of the command and the project name are links.
 * @property {string} note
 *   A failed link's note, which takes the detail line's place for a while; empty for none.
 */
/**
 * @typedef {object} JobGroup
 * @property {JobGroupKind} kind
 * @property {string} heading
 * @property {JobRow[]} jobs
 */
/**
 * The plain `Idle · N  ids  usage` line after the groups.
 *
 * @typedef {object} IdleLine
 * @property {string} label
 *   For example `Idle · 2`.
 * @property {string} ids
 *   Short session IDs separated by two spaces.
 * @property {string} usage
 *   Live usage, shown only when exactly one session is idle.
 */
/**
 * The `No lease · N  ids  usage` line after the idle line: sessions told that they keep the
 * machine busy with no active lease, while that goes on.
 *
 * @typedef {object} UnleasedLine
 * @property {string} label
 *   For example `No lease · 2`.
 * @property {string} ids
 *   Short session IDs separated by two spaces.
 * @property {string} usage
 *   Live usage, shown only for a single session.
 * @property {string[]} details
 *   One line per session for the tooltip ({@link unleasedText.details}).
 */
/**
 * @typedef {object} RecentLine
 * @property {string} command
 * @property {string} shortId
 *   The session's short ID, or empty for runs recorded before sessions were.
 * @property {string} meta
 *   Run time and age, for example `4:52 · 4 min ago`.
 * @property {string} stats
 *   Median and max of the job's runs ({@link format.stats}), or empty below
 *   {@link STATS_MIN_RUNS} runs.
 */
/**
 * @typedef {object} FirstRunState
 * @property {boolean} isDone
 *   Done was pressed (`tray.json`).
 * @property {boolean} doNotDisturb
 *   GNOME's Do Not Disturb is on, so notifications show no banners.
 */
/**
 * The first-run card, shown until Done or until the first session connects. GNOME has no Launch
 * at login switch: the shell starts the extension and `allot install` enables allotd's unit.
 *
 * @typedef {object} WelcomeCard
 * @property {boolean} doNotDisturb
 *   The card says that banners are hidden.
 */
/**
 * Everything the popup header and job list show for one moment, built by a pure function so
 * that every string is testable. The Windows tray app's `FlyoutSnapshot`.
 *
 * @typedef {object} PanelSnapshot
 * @property {PanelHeader} header
 * @property {JobGroup[]} groups
 *   Benchmark, Running and Waiting, in that order, each only when it has jobs.
 * @property {IdleLine | null} idle
 *   The idle line, or `null` when no session is idle.
 * @property {UnleasedLine | null} unleased
 *   The No lease line, or `null` when no session works without a lease.
 * @property {RecentLine[]} recent
 *   Recently finished runs, newest first; only while no job runs or waits.
 * @property {boolean} showNothing
 *   The service runs and has no jobs. The popup shows the first-run card or Recently finished
 *   instead of the "No jobs running or waiting." line when it has them.
 * @property {BenchmarkPhase | null} benchmark
 *   The live benchmark's phase, or `null` without one.
 * @property {boolean} isLastKnown
 *   The jobs come from the last state allotd served before it went away; they show dimmed and
 *   without actions.
 * @property {WelcomeCard | null} welcome
 *   The first-run card, after the idle line; `null` once it is done or a session has connected.
 */
/**
 * @typedef {object} SnapshotOptions
 * @property {ShownJobs} [jobs]
 *   The jobs to show instead of the state's, with ended stops put back (`JobStops.merge`).
 * @property {Map<number, StopView>} [stops]
 *   Kills and removals of this popup by lease; ended ones show Stopped or Removed and no longer
 *   count. Ignored for last known state.
 * @property {Map<number, AnswerView>} [answers]
 *   Answers to resizes of this popup by lease. Ignored for last known state.
 * @property {number | null} [nowMs]
 *   The moment times are shown for, in the daemon's clock; the state's own time when absent.
 *   Last known state always shows its own time.
 * @property {FirstRunState} [firstRun]
 *   Done and Do Not Disturb, for the first-run card; no card without it.
 * @property {LinkState} [links]
 *   What the panel knows about its cards' links beyond allotd's state.
 */
export const WELCOME_TITLE = "Welcome to Allot";
export const WELCOME_BODY = "When a Claude Code session runs a build, test suite or training job, it reserves cores, RAM " +
    "or GPU here first. Jobs that don't fit wait their turn. You'll see each one here and can " +
    "stop it.";
export const DO_NOT_DISTURB_TEXT = "Do Not Disturb is on · banners are hidden";
/**
 * The fewest runs whose statistics a Recently finished row shows: the median and max of a single
 * run only repeat that run.
 */
export const STATS_MIN_RUNS = 2;
const FINISHED_HOLD_MS = 60000;
/**
 * @param {ServiceStatus} status
 * @param {UiState | null} state The latest state, or the last known one while allotd is not
 *   running.
 * @param {SnapshotOptions} [options]
 * @returns {PanelSnapshot}
 */
export function panelSnapshot(status, state, options = {}) {
    var _a, _b, _c;
    var _d, _e, _f, _g, _h, _j, _k, _l, _m, _o, _p;
    const lastKnown = status !== "running";
    /** @type {Map<number, StopView>} */
    const stops = lastKnown ? new Map() : ((_d = options.stops) !== null && _d !== void 0 ? _d : new Map());
    /** @type {Map<number, AnswerView>} */
    const answers = lastKnown ? new Map() : ((_e = options.answers) !== null && _e !== void 0 ? _e : new Map());
    const generated = (_f = state === null || state === void 0 ? void 0 : state.generated_at_ms) !== null && _f !== void 0 ? _f : 0;
    const now = lastKnown ? generated : ((_g = options.nowMs) !== null && _g !== void 0 ? _g : generated);
    /** @type {Map<string, UiSession>} */
    const sessions = new Map();
    for (const session of (_h = state === null || state === void 0 ? void 0 : state.sessions) !== null && _h !== void 0 ? _h : []) {
        if (!sessions.has(session.session)) {
            sessions.set(session.session, session);
        }
    }
    const shown = (_j = options.jobs) !== null && _j !== void 0 ? _j : { active: (_k = state === null || state === void 0 ? void 0 : state.active) !== null && _k !== void 0 ? _k : [], queue: (_l = state === null || state === void 0 ? void 0 : state.queue) !== null && _l !== void 0 ? _l : [] };
    /** @param {Lease} lease */
    const isEnding = (lease) => { var _a; return ((_a = stops.get(lease.id)) === null || _a === void 0 ? void 0 : _a.phase) === "ended"; };
    const stopOf = (/** @type {Lease} */ lease) => { var _a; return (_a = stops.get(lease.id)) !== null && _a !== void 0 ? _a : null; };
    const runningSessions = new Set(shown.active.map((job) => job.lease.holder.session));
    // A stopped or removed benchmark no longer holds anything back.
    let benchmarkAhead = shown.active.some((job) => isBenchmark(job.lease) && !isEnding(job.lease));
    const othersActive = shown.active.some((job) => !isEnding(job.lease));
    const noteOf = (/** @type {number} */ id) => { var _a; var _b; return (_b = (_a = options.links) === null || _a === void 0 ? void 0 : _a.notes.get(id)) !== null && _b !== void 0 ? _b : ""; };
    /** @type {JobRow[]} */
    const benchmark = [];
    /** @type {JobRow[]} */
    const running = [];
    /** @type {JobRow[]} */
    const waiting = [];
    for (const job of shown.active) {
        const { lease } = job;
        const session = strip(lease.holder.session, lease.cwd, sessions, false);
        // A last known or stopped job has no live holder to bring forward.
        const linkRow = lastKnown || isEnding(lease) ? "recent" : "active";
        const appGone = (_m = (_a = options.links) === null || _a === void 0 ? void 0 : _a.appGone.has(lease.id)) !== null && _m !== void 0 ? _m : false;
        const row = {
            id: lease.id,
            command: lease.label,
            session,
            isQueued: false,
            card: jobCard.forActive(job, now, lastKnown, stopOf(lease), (_o = answers.get(lease.id)) !== null && _o !== void 0 ? _o : null),
            isEnding: isEnding(lease),
            hostChain: job.host_chain,
            links: jobLinks(linkRow, job.host_chain, session.cwdOpenable, appGone),
            note: noteOf(lease.id),
        };
        (isBenchmark(lease) ? benchmark : running).push(row);
    }
    for (const job of shown.queue) {
        const { lease } = job;
        const alsoRunning = runningSessions.has(lease.holder.session);
        const card = jobCard.forQueued(job, now, benchmarkAhead && !isBenchmark(lease), lastKnown, stopOf(lease), othersActive);
        const session = strip(lease.holder.session, lease.cwd, sessions, alsoRunning);
        const row = {
            id: lease.id,
            command: lease.label,
            session,
            isQueued: true,
            card,
            isEnding: isEnding(lease),
            hostChain: [],
            links: jobLinks("queued", [], session.cwdOpenable, false),
            note: noteOf(lease.id),
        };
        if (isBenchmark(lease)) {
            benchmark.push(row);
            benchmarkAhead = benchmarkAhead || !row.isEnding;
        }
        else {
            waiting.push(row);
        }
    }
    benchmark.push(...finished(state, shown, sessions, now, noteOf));
    /** @type {JobGroup[]} */
    const groups = [];
    if (benchmark.length > 0) {
        groups.push({ kind: "benchmark", heading: "Benchmark", jobs: benchmark });
    }
    if (running.length > 0) {
        groups.push({ kind: "running", heading: counted("Running", running), jobs: running });
    }
    if (waiting.length > 0) {
        groups.push({ kind: "waiting", heading: counted("Waiting", waiting), jobs: waiting });
    }
    const phase = phaseOf(benchmark, shown);
    const showsWelcome = !lastKnown &&
        state !== null &&
        state.first_session_at_ms === null &&
        ((_b = options.firstRun) === null || _b === void 0 ? void 0 : _b.isDone) === false;
    return {
        header: header(status, alive(running), alive(waiting), phase),
        groups,
        idle: idleLine([...sessions.values()], state),
        unleased: unleasedLine([...sessions.values()], now),
        recent: groups.length === 0 ? recentLines(state, now) : [],
        showNothing: !lastKnown && groups.length === 0,
        benchmark: phase,
        isLastKnown: lastKnown,
        welcome: showsWelcome ? { doNotDisturb: (_p = (_c = options.firstRun) === null || _c === void 0 ? void 0 : _c.doNotDisturb) !== null && _p !== void 0 ? _p : false } : null,
    };
}
/**
 * @param {ServiceStatus} status
 * @param {number} running
 * @param {number} waiting
 * @param {BenchmarkPhase | null} phase
 * @returns {PanelHeader}
 */
function header(status, running, waiting, phase) {
    switch (status) {
        case "starting":
            return { glyph: "error", summary: "Starting service…" };
        case "stopped":
            return { glyph: "error", summary: "Service stopped" };
        case "off_bus":
            return { glyph: "error", summary: "Service off the session bus" };
        case "incompatible":
            return { glyph: "error", summary: "Service needs an update" };
        case "running":
            break;
    }
    const glyph = running > 0 || phase === "running-alone" ? "busy" : "idle";
    return { glyph, summary: summary(running, waiting, phase) };
}
/**
 * @param {number} running
 * @param {number} waiting
 * @param {BenchmarkPhase | null} phase
 * @returns {string}
 */
function summary(running, waiting, phase) {
    switch (phase) {
        case "draining":
            return running > 0 ? `${running} running · benchmark waiting` : "Benchmark waiting";
        case "waiting-for-quiet":
            return "Benchmark waiting for quiet";
        case "running-alone":
            return "Benchmark running alone";
        case null:
            return counts(running, waiting);
    }
}
/**
 * @param {number} running
 * @param {number} waiting
 * @returns {string}
 */
function counts(running, waiting) {
    const parts = [];
    if (running > 0) {
        parts.push(`${running} running`);
    }
    if (waiting > 0) {
        parts.push(`${waiting} waiting`);
    }
    return parts.length === 0 ? "Idle" : parts.join(" · ");
}
/**
 * An active benchmark runs alone; a queued one either drains the machine or, once it is at
 * the head and drained, measures the background load.
 *
 * @param {JobRow[]} rows
 * @param {ShownJobs} shown
 * @returns {BenchmarkPhase | null}
 */
function phaseOf(rows, shown) {
    var _a, _b;
    const live = rows.filter((row) => !row.isEnding);
    const [first] = live;
    if (first === undefined) {
        return null;
    }
    const activeIds = new Set(shown.active.map((job) => job.lease.id));
    if (live.some((row) => activeIds.has(row.id))) {
        return "running-alone";
    }
    const verdict = (_a = shown.queue.find((job) => job.lease.id === first.id)) === null || _a === void 0 ? void 0 : _a.verdict;
    switch ((_b = verdict === null || verdict === void 0 ? void 0 : verdict.benchmark) === null || _b === void 0 ? void 0 : _b.phase) {
        case "measuring":
        case "noisy":
            return "waiting-for-quiet";
        default:
            return "draining";
    }
}
/**
 * @param {UiSession[]} sessions
 * @param {UiState | null} state
 * @returns {IdleLine | null}
 */
function idleLine(sessions, state) {
    if (state === null) {
        return null;
    }
    const busy = new Set([
        ...state.active.map((job) => job.lease.holder.session),
        ...state.queue.map((job) => job.lease.holder.session),
    ]);
    // A session working with no lease is not idle: the No lease line shows it.
    const idle = sessions.filter((session) => !busy.has(session.session) && session.unleased === null);
    const [only] = idle;
    if (only === undefined) {
        return null;
    }
    return {
        label: `Idle · ${idle.length}`,
        ids: idle.map((session) => format.shortId(session.session)).join("  "),
        usage: idle.length === 1 ? format.usage(only.usage) : "",
    };
}
/**
 * @param {UiSession[]} sessions
 * @param {number} now
 * @returns {UnleasedLine | null}
 */
function unleasedLine(sessions, now) {
    /** @type {string[]} */
    const ids = [];
    /** @type {string[]} */
    const details = [];
    for (const session of sessions) {
        if (session.unleased !== null) {
            ids.push(format.shortId(session.session));
            details.push(unleasedText.details(session, session.unleased, now));
        }
    }
    if (ids.length === 0) {
        return null;
    }
    const only = ids.length === 1 ? sessions.find((session) => session.unleased !== null) : null;
    return {
        label: `No lease · ${ids.length}`,
        ids: ids.join("  "),
        usage: only ? format.usage(only.usage) : "",
        details,
    };
}
/**
 * Benchmarks that finished on their own in the last `FINISHED_HOLD_MS`, from allotd's recent
 * runs, so the card survives a restart of the shell. A killed one already showed Stopped.
 *
 * @param {UiState | null} state
 * @param {ShownJobs} shown
 * @param {Map<string, UiSession>} sessions
 * @param {number} now
 * @param {(id: number) => string} noteOf
 * @returns {JobRow[]}
 */
function finished(state, shown, sessions, now, noteOf) {
    var _a, _b;
    const live = new Set([
        ...shown.active.map((job) => job.lease.id),
        ...shown.queue.map((job) => job.lease.id),
    ]);
    /** @type {JobRow[]} */
    const rows = [];
    for (const run of (_a = state === null || state === void 0 ? void 0 : state.recent) !== null && _a !== void 0 ? _a : []) {
        const { noise, lease_id: id } = run;
        if (noise === null ||
            id === null ||
            (run.end_cause !== null && run.end_cause !== "released") ||
            now - run.ended_at_ms >= FINISHED_HOLD_MS ||
            live.has(id)) {
            continue;
        }
        const session = strip((_b = run.session) !== null && _b !== void 0 ? _b : "", run.cwd, sessions, false);
        rows.push({
            id,
            command: run.command,
            session,
            isQueued: false,
            card: jobCard.forFinished(run, noise),
            isEnding: true,
            hostChain: [],
            links: jobLinks("recent", [], session.cwdOpenable, false),
            note: noteOf(id),
        });
    }
    return rows;
}
/**
 * @param {UiState | null} state
 * @param {number} now
 * @returns {RecentLine[]}
 */
function recentLines(state, now) {
    var _a;
    return ((_a = state === null || state === void 0 ? void 0 : state.recent) !== null && _a !== void 0 ? _a : []).map((run) => {
        const ran = format.duration((run.ended_at_ms - run.started_at_ms) / 1000);
        const ago = format.ago(Math.floor(Math.max(0, now - run.ended_at_ms) / 1000));
        return {
            command: run.command,
            shortId: run.session === null ? "" : format.shortId(run.session),
            meta: `${ran} · ${ago}`,
            stats: run.stats !== null && run.stats.runs >= STATS_MIN_RUNS ? format.stats(run.stats) : "",
        };
    });
}
/**
 * While every card in a group shows Stopped or Removed, the heading keeps their number until
 * they collapse, as the handoff prototype does.
 *
 * @param {string} label
 * @param {JobRow[]} rows
 * @returns {string}
 */
function counted(label, rows) {
    const live = alive(rows);
    return `${label} · ${live > 0 ? live : rows.length}`;
}
/**
 * @param {JobRow[]} rows
 * @returns {number}
 */
function alive(rows) {
    return rows.filter((row) => !row.isEnding).length;
}
/**
 * @param {Lease} lease
 * @returns {boolean}
 */
function isBenchmark(lease) {
    return lease.kind === "benchmark_exclusive";
}
/**
 * A queued card of a session that also runs a job says so instead of repeating the session's
 * usage, which its running card already shows.
 *
 * @param {string} key
 * @param {string} jobCwd
 * @param {Map<string, UiSession>} sessions
 * @param {boolean} alsoRunning
 * @returns {SessionStrip}
 */
function strip(key, jobCwd, sessions, alsoRunning) {
    var _a, _b;
    const session = sessions.get(key);
    const ownCwd = (_a = session === null || session === void 0 ? void 0 : session.cwd) !== null && _a !== void 0 ? _a : "";
    const cwd = ownCwd || jobCwd;
    let usage = "";
    if (alsoRunning) {
        usage = "also running";
    }
    else if (session !== undefined) {
        usage = format.usage(session.usage);
    }
    return {
        shortId: format.shortId(key),
        project: format.project(cwd),
        projectPath: cwd,
        cwdOpenable: ownCwd !== "" && (session === null || session === void 0 ? void 0 : session.cwd_openable) === true,
        usage,
        gaps: unleasedText.gaps((_b = session === null || session === void 0 ? void 0 : session.gaps) !== null && _b !== void 0 ? _b : []),
    };
}
