// Generated from apps/kde/src/http-client.js by apps/kde/tools/emit.mjs (pnpm build); do not edit.
var __awaiter = (this && this.__awaiter) || function (thisArg, _arguments, P, generator) {
    function adopt(value) { return value instanceof P ? value : new P(function (resolve) { resolve(value); }); }
    return new (P || (P = Promise))(function (resolve, reject) {
        function fulfilled(value) { try { step(generator.next(value)); } catch (e) { reject(e); } }
        function rejected(value) { try { step(generator["throw"](value)); } catch (e) { reject(e); } }
        function step(result) { result.done ? resolve(result.value) : adopt(result.value).then(fulfilled, rejected); }
        step((generator = generator.apply(thisArg, _arguments || [])).next());
    });
};
import { decodeAnswerResponse, decodeCommandTest, decodeFitPreview, decodeKillResponse, decodeRemoveResponse, decodeSettingsRefusal, decodeSettingsState, } from "./contract.g.mjs";
import { TimeoutError, conflictReason, pollResult, rethrowCancelled, runningState, settingsFailure, stoppedOrRethrow, } from "./shared/results.mjs";
import * as answerResult from "./shared/answer-result.mjs";
import * as stopResult from "./shared/stop-result.mjs";
/**
 * @import {
 *   Change,
 *   ClassifyRequest,
 *   CommandTest,
 *   FitPreview,
 *   SettingsPatch,
 *   SettingsState,
 *   ShutdownRequest,
 * } from "./contract.g.mjs"
 */
/**
 * @import {
 *   PollResult,
 *   SettingsFailure,
 *   SettingsFailureKind,
 *   SettingsReply,
 * } from "./shared/results.mjs"
 */
/** @import { ResizeAnswer } from "./contract.g.mjs" */
/** @import { AnswerResult } from "./shared/answer-result.mjs" */
/** @import { StopResult } from "./shared/stop-result.mjs" */
/** @typedef {"GET" | "POST" | "PATCH"} HttpMethod */
/**
 * @typedef {object} HttpRequest
 * @property {HttpMethod} method
 * @property {string} url
 * @property {string | null} token
 *   Sent as a bearer token when set.
 * @property {number} timeoutSecs
 * @property {string} [body]
 *   JSON, sent with its content type, when the route takes a body.
 */
/**
 * @typedef {object} HttpResponse
 * @property {number} status
 * @property {string} body
 */
/**
 * Sends one request. Rejects with `CancelledError` when the widget is being closed, with
 * `TimeoutError` when nothing answers in time, and with any other error when nothing answers.
 *
 * @callback SendRequest
 * @param {HttpRequest} request
 * @returns {Promise<HttpResponse>}
 */
/**
 * Reads the token file; `null` when it does not exist.
 *
 * @callback ReadText
 * @returns {Promise<string | null>}
 */
const REQUEST_TIMEOUT_SECS = 3;
// allotd answers a kill after up to three sweeps over the tree, each waiting out the grace
// period of the processes that ignore SIGTERM.
const STOP_TIMEOUT_SECS = 10;
// An update call answers at once, but allotd may be busy writing the release it found.
const UPDATE_TIMEOUT_SECS = 10;
/** @type {ShutdownRequest} */
const PANEL_STOP = { by: "panel" };
/**
 * The widget's HTTP client for allotd's routes, with the token from `~/.allot/token`. It never
 * starts allotd by itself; that is the user's Start service.
 */
export class DaemonClient {
    /**
     * @param {object} options
     * @param {number} options.port allotd's loopback port.
     * @param {SendRequest} options.send
     * @param {ReadText} options.readToken Read on first use and after a 401.
     */
    constructor(options) {
        /** @type {string | null} */
        this._token = null;
        this._port = options.port;
        this._base = `http://127.0.0.1:${options.port}/`;
        this._send = options.send;
        this._readToken = options.readToken;
    }
    /**
     * `GET /ui/state`, mapped to a service status.
     *
     * @returns {Promise<PollResult>} Rejects only with `CancelledError`.
     */
    poll() {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._sendWithToken("ui/state");
            }
            catch (error) {
                return stoppedOrRethrow(error);
            }
            if (response === null) {
                return pollResult("stopped", { detail: "no token in ~/.allot/token" });
            }
            switch (response.status) {
                case 200:
                    return runningState(response.body);
                case 404:
                    return this._withoutUiState();
                case 503:
                    return pollResult("starting", { detail: "the daemon has no first sample yet" });
                case 401:
                    return pollResult("incompatible", { detail: "the daemon refused the token" });
                default:
                    return pollResult("incompatible", {
                        detail: `GET /ui/state answered ${response.status}`,
                    });
            }
        });
    }
    /**
     * `GET /health`, which needs no token; the version of a healthy daemon, or `null` when nothing
     * healthy answers.
     *
     * @returns {Promise<string | null>} Rejects only with `CancelledError`.
     */
    healthVersion() {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._request("health", null);
            }
            catch (error) {
                rethrowCancelled(error);
                return null;
            }
            if (response.status !== 200) {
                return null;
            }
            try {
                const health = JSON.parse(response.body);
                return typeof (health === null || health === void 0 ? void 0 : health.version) === "string" ? health.version : null;
            }
            catch (_a) {
                return null;
            }
        });
    }
    /**
     * `POST /shutdown` from Stop service: allotd writes the stop record, so no session starts it
     * again, then accepts and stops. Start service needs nothing of the kind, since every start of
     * allotd clears the record. A restart sends no body, so no record is written.
     *
     * @param {object} [options]
     * @param {boolean} [options.record] Whether allotd writes the stop record; true unless a
     *   restart follows.
     * @returns {Promise<string | null>} `null` when allotd accepted, else why not. Rejects only
     *   with `CancelledError`.
     */
    shutdown() {
        return __awaiter(this, arguments, void 0, function* (options = {}) {
            const body = options.record === false ? undefined : PANEL_STOP;
            let response;
            try {
                response = yield this._sendWithToken("shutdown", "POST", REQUEST_TIMEOUT_SECS, body);
            }
            catch (error) {
                rethrowCancelled(error);
                return error instanceof Error ? error.message : String(error);
            }
            if (response === null) {
                return "no token in ~/.allot/token";
            }
            return response.status === 202 ? null : `POST /shutdown answered ${response.status}`;
        });
    }
    /**
     * `POST /update/check`: allotd looks for a newer release now.
     *
     * @returns {Promise<string | null>} `null` when allotd accepted, else why not. Rejects only
     *   with `CancelledError`.
     */
    checkUpdate() {
        return this._updateRoute("update/check", 202);
    }
    /**
     * `POST /update/start`: allotd starts `allot update` for the release its last check found. The
     * panel never downloads or runs anything itself.
     *
     * @returns {Promise<string | null>} `null` when allotd accepted, else why not. Rejects only
     *   with `CancelledError`.
     */
    startUpdate() {
        return this._updateRoute("update/start", 202);
    }
    /**
     * `POST /update/announced`: this panel raised the notification for `version`, so no other
     * panel and no restart raises it again.
     *
     * @param {string} version
     * @returns {Promise<string | null>} `null` when allotd recorded it, else why not. Rejects only
     *   with `CancelledError`.
     */
    updateAnnounced(version) {
        return this._updateRoute("update/announced", 200, { version });
    }
    /**
     * Sends every later request to `port`, such as after a restart on a new port.
     *
     * @param {number} port
     */
    usePort(port) {
        this._port = port;
        this._base = `http://127.0.0.1:${port}/`;
    }
    /** The port requests go to. */
    get port() {
        return this._port;
    }
    /**
     * `GET /settings`: every setting with its spec, value and the file's revision.
     *
     * @returns {Promise<SettingsReply<SettingsState>>} Rejects only with `CancelledError`.
     */
    settings() {
        return this._settingsRoute("settings", "GET", undefined, decodeSettingsState);
    }
    /**
     * `PATCH /settings`: writes the changes together or not at all.
     *
     * @param {SettingsPatch} patch
     * @returns {Promise<SettingsReply<SettingsState>>} The new state. Rejects only with
     *   `CancelledError`.
     */
    changeSettings(patch) {
        return this._settingsRoute("settings", "PATCH", patch, decodeSettingsState);
    }
    /**
     * `POST /settings/preview`: what fits with unsaved changes on top of the file.
     *
     * @param {Change[]} changes
     * @returns {Promise<SettingsReply<FitPreview>>} Rejects only with `CancelledError`.
     */
    previewSettings(changes) {
        return this._settingsRoute("settings/preview", "POST", { changes }, decodeFitPreview);
    }
    /**
     * `POST /classify`: how the hook treats a command line under the file's rules, or under
     * unsaved changes to them.
     *
     * @param {ClassifyRequest} request
     * @returns {Promise<SettingsReply<CommandTest>>} Rejects only with `CancelledError`.
     */
    classify(request) {
        return this._settingsRoute("classify", "POST", request, decodeCommandTest);
    }
    /**
     * `POST /leases/{id}/kill`.
     *
     * @param {number} lease
     * @returns {Promise<StopResult>} Rejects only with `CancelledError`.
     */
    kill(lease) {
        return this._stop(`leases/${lease}/kill`, (body) => stopResult.killed(decodeKillResponse(body)));
    }
    /**
     * `POST /leases/{id}/remove`.
     *
     * @param {number} lease
     * @returns {Promise<StopResult>} Rejects only with `CancelledError`.
     */
    remove(lease) {
        return this._stop(`leases/${lease}/remove`, (body) => stopResult.removed(decodeRemoveResponse(body)));
    }
    /**
     * `POST /leases/{id}/answer`: the user's answer to a resize. The body carries the answer only,
     * so allotd uses the lease's asked cores, and there is no session in the query, so allotd tells
     * the lease's own.
     *
     * @param {number} lease
     * @param {ResizeAnswer} answer
     * @returns {Promise<AnswerResult>} Rejects only with `CancelledError`.
     */
    answer(lease, answer) {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._sendWithToken(`leases/${lease}/answer`, "POST", STOP_TIMEOUT_SECS, { answer });
            }
            catch (error) {
                rethrowCancelled(error);
                return answerResult.refused(error instanceof TimeoutError
                    ? `the service did not answer within ${STOP_TIMEOUT_SECS} s`
                    : "the service is not running");
            }
            if (response === null) {
                return answerResult.refused("the service's token file is missing");
            }
            if (response.status !== 200) {
                return answerResult.refused(answerRefusal(response.status, response.body.trim()));
            }
            try {
                return answerResult.taken(decodeAnswerResponse(JSON.parse(response.body)));
            }
            catch (_a) {
                return answerResult.refused("the service's answer could not be read");
            }
        });
    }
    /**
     * @param {string} path
     * @param {(body: unknown) => StopResult} ended Reads allotd's answer; throws when it cannot.
     * @returns {Promise<StopResult>}
     */
    _stop(path, ended) {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._sendWithToken(path, "POST", STOP_TIMEOUT_SECS);
            }
            catch (error) {
                rethrowCancelled(error);
                return stopResult.refused(error instanceof TimeoutError
                    ? `the service did not answer within ${STOP_TIMEOUT_SECS} s`
                    : "the service is not running");
            }
            if (response === null) {
                return stopResult.refused("the service's token file is missing");
            }
            if (response.status !== 200) {
                return stopResult.refused(stopRefusal(response.status, response.body.trim()));
            }
            try {
                return ended(JSON.parse(response.body));
            }
            catch (_a) {
                return stopResult.refused("the service's answer could not be read");
            }
        });
    }
    /**
     * The update routes refuse in plain text.
     *
     * @param {string} path
     * @param {number} accepted The status of an accepted call.
     * @param {object} [body] Sent as JSON.
     * @returns {Promise<string | null>}
     */
    _updateRoute(path, accepted, body) {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._sendWithToken(path, "POST", UPDATE_TIMEOUT_SECS, body);
            }
            catch (error) {
                rethrowCancelled(error);
                return error instanceof TimeoutError
                    ? "the service did not answer"
                    : "the service is not running";
            }
            if (response === null) {
                return "the service's token file is missing";
            }
            return response.status === accepted ? null : updateRefusal(response.status, response.body);
        });
    }
    /**
     * @template T
     * @param {string} path
     * @param {HttpMethod} method
     * @param {object | undefined} body
     * @param {(json: unknown) => T} decodeValue Throws when the answer is not a `T`.
     * @returns {Promise<SettingsReply<T>>}
     */
    _settingsRoute(path, method, body, decodeValue) {
        return __awaiter(this, void 0, void 0, function* () {
            let response;
            try {
                response = yield this._sendWithToken(path, method, REQUEST_TIMEOUT_SECS, body);
            }
            catch (error) {
                rethrowCancelled(error);
                return settingsFailure("unreachable", error instanceof Error ? error.message : String(error));
            }
            if (response === null) {
                return settingsFailure("key", "no token in ~/.allot/token");
            }
            if (response.status === 200) {
                try {
                    return { ok: true, value: decodeValue(JSON.parse(response.body)) };
                }
                catch (error) {
                    return settingsFailure("failed", `the service's answer could not be read: ${error}`);
                }
            }
            if (response.status === 401) {
                return settingsFailure("key", "the service refused the token");
            }
            return { ok: false, failure: settingsRefusal(response) };
        });
    }
    // allotd v0.1 has no /ui/state, and answers 404 for it.
    _withoutUiState() {
        return __awaiter(this, void 0, void 0, function* () {
            const version = yield this.healthVersion();
            if (version === null) {
                return pollResult("stopped", { detail: "GET /ui/state answered 404" });
            }
            return pollResult("incompatible", { version, detail: `allotd ${version} has no /ui/state` });
        });
    }
    /**
     * @param {string} path
     * @param {HttpMethod} [method]
     * @param {number} [timeoutSecs]
     * @param {object} [body] Sent as JSON.
     * @returns {Promise<HttpResponse | null>} `null` when there is no token to send.
     */
    _sendWithToken(path_1) {
        return __awaiter(this, arguments, void 0, function* (path, method = "GET", timeoutSecs = REQUEST_TIMEOUT_SECS, body) {
            const token = yield this._currentToken();
            if (token === null) {
                return null;
            }
            const json = body === undefined ? undefined : JSON.stringify(body);
            const response = yield this._request(path, token, method, timeoutSecs, json);
            if (response.status !== 401) {
                return response;
            }
            // allotd writes a new token when its token file was deleted, and this client may still hold
            // the old one.
            this._token = null;
            const fresh = yield this._currentToken();
            return fresh === null ? null : this._request(path, fresh, method, timeoutSecs, json);
        });
    }
    /**
     * @param {string} path
     * @param {string | null} token
     * @param {HttpMethod} [method]
     * @param {number} [timeoutSecs]
     * @param {string} [body]
     * @returns {Promise<HttpResponse>}
     */
    _request(path, token, method = "GET", timeoutSecs = REQUEST_TIMEOUT_SECS, body) {
        /** @type {HttpRequest} */
        const request = { method, url: this._base + path, token, timeoutSecs };
        if (body !== undefined) {
            request.body = body;
        }
        return this._send(request);
    }
    /** @returns {Promise<string | null>} */
    _currentToken() {
        return __awaiter(this, void 0, void 0, function* () {
            var _a;
            var _b;
            if (this._token !== null) {
                return this._token;
            }
            const read = (_b = (_a = (yield this._readToken())) === null || _a === void 0 ? void 0 : _a.trim()) !== null && _b !== void 0 ? _b : "";
            this._token = read === "" ? null : read;
            return this._token;
        });
    }
}
/**
 * @param {number} status
 * @param {string} body
 * @returns {string}
 */
function stopRefusal(status, body) {
    switch (status) {
        case 409:
            return conflictReason(body);
        case 404:
            return "the job no longer exists";
        case 503:
            return "the service has just started; try again";
        case 401:
            return "the service refused the token";
        default:
            return `the service answered ${status}`;
    }
}
/**
 * allotd's refusals of an answer say why in plain text, which shows as it is.
 *
 * @param {number} status
 * @param {string} body
 * @returns {string}
 */
function answerRefusal(status, body) {
    switch (status) {
        case 403:
        case 404:
        case 409:
        case 422:
            if (body !== "") {
                return body;
            }
            return status === 404 ? "the job no longer exists" : `the service answered ${status}`;
        default:
            return stopRefusal(status, body);
    }
}
/**
 * @param {number} status
 * @param {string} body
 * @returns {string}
 */
function updateRefusal(status, body) {
    const text = body.trim();
    switch (status) {
        case 404:
            return "the service is too old to check for updates";
        case 401:
            return "the service refused the token";
        default:
            return text === "" ? `the service answered ${status}` : text;
    }
}
/** @type {Readonly<Record<number, SettingsFailureKind>>} */
const REFUSAL_KINDS = {
    404: "outdated", // An allotd that serves /ui/state but not /settings predates Settings.
    409: "conflict",
    422: "invalid",
    423: "held",
    503: "unavailable",
};
/**
 * A refused settings request. Settings routes refuse with a `SettingsRefusal`; a body that is
 * not one, such as a 500's plain text, keeps its text as the message.
 *
 * @param {HttpResponse} response
 * @returns {SettingsFailure}
 */
function settingsRefusal(response) {
    var _a;
    const kind = (_a = REFUSAL_KINDS[response.status]) !== null && _a !== void 0 ? _a : "failed";
    try {
        const refusal = decodeSettingsRefusal(JSON.parse(response.body));
        return {
            kind,
            message: refusal.message,
            problems: refusal.problems,
            revision: refusal.revision,
        };
    }
    catch (_b) {
        const text = response.body.trim();
        return {
            kind,
            message: text === "" ? `the service answered ${response.status}` : text,
            problems: [],
            revision: null,
        };
    }
}
