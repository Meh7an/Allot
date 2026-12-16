import assert from "node:assert/strict";
import { test } from "node:test";

import { fixtureText } from "../../gnome/tests/support.mjs";
import { CancelledError, TimeoutError } from "../../gnome/allot@mehran.tech/lib/results.js";
import { DaemonClient } from "../src/http-client.js";
import { FakeTransport } from "./support.mjs";

/** @import { HttpRequest, HttpResponse } from "../src/http-client.js" */

/**
 * @param {(request: HttpRequest) => HttpResponse | Promise<HttpResponse>} handler
 * @param {{ value: string | null }} [token]
 */
function client(handler, token = { value: "t" }) {
  const transport = new FakeTransport(handler);
  const daemon = new DaemonClient({
    port: 47999,
    send: transport.send,
    readToken: async () => token.value,
  });
  return { daemon, transport };
}

const WHY = "lease 42 already holds 8 cores; ask for more than that";

test("an answer posts only the answer to the lease, with the token and no query", async () => {
  const { daemon, transport } = client(() => ({
    status: 200,
    body: fixtureText("answer-response-more.json"),
  }));

  await daemon.answer(42, "keep");

  assert.deepEqual(transport.requests, [
    {
      method: "POST",
      url: "http://127.0.0.1:47999/leases/42/answer",
      token: "t",
      timeoutSecs: 10,
      body: '{"answer":"keep"}',
    },
  ]);
});

test("every answer goes by its wire name", async () => {
  for (const answer of /** @type {const} */ (["more", "keep", "pin"])) {
    const { daemon, transport } = client(() => ({
      status: 200,
      body: fixtureText("answer-response-pin.json"),
    }));

    await daemon.answer(42, answer);

    assert.equal(transport.requests[0]?.body, JSON.stringify({ answer }));
  }
});

test("a 200 decodes the answer-response fixture to the lease's cores", async () => {
  const { daemon } = client(() => ({
    status: 200,
    body: fixtureText("answer-response-more.json"),
  }));

  assert.deepEqual(await daemon.answer(42, "more"), {
    answered: true,
    cores: 10,
    ramMb: 8192,
    text: "",
  });
});

test("a refusal gives allotd's body as the reason", async () => {
  for (const status of [403, 404, 409, 422]) {
    const { daemon } = client(() => ({ status, body: `${WHY}\n` }));

    assert.deepEqual(await daemon.answer(42, "more"), {
      answered: false,
      cores: null,
      ramMb: null,
      text: WHY,
    });
  }
});

test("without a body the status says what happened", async () => {
  const cases = [
    [404, "the job no longer exists"],
    [503, "the service has just started; try again"],
    [401, "the service refused the token"],
    [500, "the service answered 500"],
    [409, "the service answered 409"],
  ];
  for (const [status, reason] of cases) {
    const { daemon } = client(() => ({ status: Number(status), body: "" }));

    assert.equal((await daemon.answer(42, "keep")).text, reason);
  }
});

test("no service, no answer in time and a garbled answer are refusals", async () => {
  const refused = client(() => Promise.reject(new Error("connection refused"))).daemon;
  const timedOut = client(() => Promise.reject(new TimeoutError())).daemon;
  const garbled = client(() => ({ status: 200, body: "{}" })).daemon;

  assert.equal((await refused.answer(42, "keep")).text, "the service is not running");
  assert.equal((await timedOut.answer(42, "keep")).text, "the service did not answer within 10 s");
  assert.equal((await garbled.answer(42, "keep")).text, "the service's answer could not be read");
});

test("a missing token sends nothing, and a cancel rejects", async () => {
  const none = client(() => ({ status: 200, body: "" }), { value: null });
  assert.equal((await none.daemon.answer(42, "keep")).text, "the service's token file is missing");
  assert.deepEqual(none.transport.requests, []);

  const { daemon } = client(() => Promise.reject(new CancelledError()));
  await assert.rejects(daemon.answer(42, "keep"), CancelledError);
});
