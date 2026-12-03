import assert from "node:assert/strict";
import { test } from "node:test";

import { CancelledError, TimeoutError } from "../../gnome/allot@mehran.tech/lib/results.js";
import { DaemonClient } from "../src/http-client.js";
import { FakeTransport } from "./support.mjs";

/** @import { HttpRequest, HttpResponse } from "../src/http-client.js" */

/**
 * @param {(request: HttpRequest) => HttpResponse} handler
 * @param {string | null} [token]
 */
function client(handler, token = "t") {
  const transport = new FakeTransport(handler);
  const daemon = new DaemonClient({ port: 1, send: transport.send, readToken: async () => token });
  return { daemon, transport };
}

test("the update routes post with the token, and the announcement names the release", async () => {
  const { daemon, transport } = client((request) =>
    request.url.endsWith("/update/announced")
      ? { status: 200, body: "{}" }
      : { status: 202, body: "{}" },
  );

  assert.equal(await daemon.checkUpdate(), null);
  assert.equal(await daemon.startUpdate(), null);
  assert.equal(await daemon.updateAnnounced("0.7.0"), null);

  assert.deepEqual(
    transport.requests.map((request) => [request.method, request.url, request.token, request.body]),
    [
      ["POST", "http://127.0.0.1:1/update/check", "t", undefined],
      ["POST", "http://127.0.0.1:1/update/start", "t", undefined],
      ["POST", "http://127.0.0.1:1/update/announced", "t", '{"version":"0.7.0"}'],
    ],
  );
  assert.equal(transport.requests[2]?.timeoutSecs, 10);
});

test("an update route says why allotd refused, in its own words", async () => {
  const conflict = client(() => ({ status: 409, body: "an update is already running\n" }));
  assert.equal(await conflict.daemon.startUpdate(), "an update is already running");

  const old = client(() => ({ status: 404, body: "" }));
  assert.equal(await old.daemon.checkUpdate(), "the service is too old to check for updates");

  const denied = client(() => ({ status: 401, body: "" }));
  assert.equal(await denied.daemon.checkUpdate(), "the service refused the token");

  const failed = client(() => ({ status: 500, body: "" }));
  assert.equal(await failed.daemon.startUpdate(), "the service answered 500");

  const wrong = client(() => ({ status: 200, body: "" }));
  assert.equal(await wrong.daemon.checkUpdate(), "the service answered 200");
});

test("an update route without a token, a service or an answer says so", async () => {
  const noToken = client(() => ({ status: 202, body: "" }), null);
  assert.equal(await noToken.daemon.checkUpdate(), "the service's token file is missing");
  assert.deepEqual(noToken.transport.requests, []);

  const down = client(() => {
    throw new Error("Connection refused");
  });
  assert.equal(await down.daemon.startUpdate(), "the service is not running");

  const slow = client(() => {
    throw new TimeoutError();
  });
  assert.equal(await slow.daemon.updateAnnounced("0.7.0"), "the service did not answer");

  const cancelled = client(() => {
    throw new CancelledError();
  });
  await assert.rejects(cancelled.daemon.checkUpdate(), CancelledError);
});
