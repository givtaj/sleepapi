import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import test from "node:test";
import { connect } from "../index.js";
import { createWelcomeEmailWorker } from "../../../examples/messaging-js/worker.mjs";

const base = "http://sleepapi.test";
const message = { to: "ada@example.test", subject: "Hello", text: "Hi" };
const sms = { to: "+12025550123", text: "Hi" };

function fakeServer(respond) {
  const requests = [];
  const client = connect(base, {
    async fetch(url, init) {
      const request = { path: new URL(url).pathname, method: init.method };
      if (init.body !== undefined) request.json = JSON.parse(init.body);
      requests.push(request);
      return respond(request, requests.length);
    },
  });
  return { client, requests };
}

const created = id => Response.json({ run_id: id, generation: 1 }, { status: 201 });
const deleted = () => new Response(null, { status: 204 });

test("connect rejects unusable bases and preserves an HTTPS reverse proxy prefix", async () => {
  for (const invalid of ["localhost", "https://", "ftp://example.test", "file:///tmp/api",
    "https://user@example.test", "https://:secret@example.test",
    base + "/api?token=q", base + "/api#fragment", base + "/api?", base + "/api#"]) {
    assert.throws(() => connect(invalid), TypeError);
  }
  const prefix = "https://example.test/test/%23api";
  const calls = [];
  const client = connect(new URL(prefix + "/"), {
    async fetch(url, { method }) {
      calls.push(url);
      return method === "POST" ? created("mail") : deleted();
    },
  });
  await client.withRun({ email: [{ status: 200 }] }, run => {
    assert.equal(run.providerBaseUrl("resend"), prefix + "/runs/mail/providers/1/resend");
  });
  assert.deepEqual(calls, [prefix + "/runs", prefix + "/runs/mail"]);
});

test("senders carry complete envelopes, return raw responses, and use independent sequences", async () => {
  const { client, requests } = fakeServer(({ path, method }, n) => {
    if (path === "/runs") return created(n === 1 ? "mail" : "text");
    if (path === "/runs/mail/email") {
      return new Response("limited", { status: 429, headers: { "Retry-After": "1" } });
    }
    if (path === "/runs/text/sms") return Response.json({ id: "sms123" }, { status: 202 });
    if (path === "/runs/mail/messages") {
      return Response.json({ run_id: "mail", generation: 1,
        messages: [{ attempt: 1, channel: "email", status: 429, message }] });
    }
    if (path === "/runs/text/messages") {
      return Response.json({ run_id: "text", generation: 1,
        messages: [{ attempt: 1, channel: "sms", status: 202, message: sms }] });
    }
    if (path === "/runs/text/receipts") {
      return Response.json({ run_id: "text", generation: 1,
        receipts: [{ attempt: 1, outcome: "completed" }] });
    }
    assert.equal(method, "DELETE");
    return deleted();
  });
  let closedSender;
  const result = await client.withRun({
    email: [{ status: 429, durationMs: 5, retryAfterSeconds: 1, body: { error: "limited" } }],
    sms: [{ status: 202, durationMs: 7, body: { id: "sms123" } }],
    ttlMs: 10_000,
  }, async run => {
    const { sendEmail, sendSms } = run;
    closedSender = sendEmail;
    assert.equal(run.providerBaseUrl("resend"), base + "/runs/mail/providers/1/resend");
    assert.equal(run.providerBaseUrl("twilio"), base + "/runs/text/providers/1/twilio");
    assert.equal(run.providerBaseUrl("ses"), base + "/runs/mail/providers/1/ses");
    assert.equal(run.providerBaseUrl("sns"), base + "/runs/text/providers/1/sns");
    assert.throws(() => run.providerBaseUrl("aws"), /Supported providers/);
    const response = await sendEmail(message);
    assert.equal(response.status, 429);
    assert.equal(response.headers.get("Retry-After"), "1");
    assert.equal(await response.text(), "limited");
    assert.deepEqual(await (await sendSms(sms)).json(), { id: "sms123" });
    assert.deepEqual((await run.emailAttempts()).map(a => a.message), [message]);
    assert.equal((await run.smsReceipts())[0].outcome, "completed");
    return 17;
  });
  assert.equal(result, 17);
  await assert.rejects(closedSender(message), /closed/);
  assert.deepEqual(requests[0].json, {
    sequence: [{ status_code: 429, duration_ms: 5, fixture: {
      content_type: "application/json", headers: { "retry-after": "1" }, body: '{"error":"limited"}',
    } }],
    ttl_ms: 10_000,
  });
  assert.deepEqual(requests[2].json, { generation: 1, message });
  assert.deepEqual(requests[3].json, { generation: 1, message: sms });
  assert.deepEqual(requests.slice(-2).map(r => [r.method, r.path]), [
    ["DELETE", "/runs/mail"], ["DELETE", "/runs/text"],
  ]);
});

test("a failing step with only retryAfterSeconds answers with an error in Resend's form", async () => {
  const { client, requests } = fakeServer(({ method }) => method === "DELETE" ? deleted() : created("mail"));
  await client.withRun({
    email: [
      { status: 429, retryAfterSeconds: 1 },
      { status: 503, retryAfterSeconds: 2 },
      { status: 429, retryAfterSeconds: 3, body: null },
      { status: 202, retryAfterSeconds: 4 },
    ],
  }, () => {});
  const retryLater = "Simulated provider asks to retry later.";
  assert.deepEqual(requests[0].json.sequence.map(step => JSON.parse(step.fixture.body)), [
    { statusCode: 429, name: "rate_limit_exceeded", message: retryLater },
    { statusCode: 503, name: "application_error", message: retryLater },
    null,
    null,
  ]);
});

for (const [kind, name, config] of [
  ["run", "ttl_ms", { email: [{ status: 202 }], ttl_ms: 5 }],
  ["step", "retryAfter", { email: [{ status: 429, retryAfter: 1 }] }],
  ["fault", "after_bytes", { email: [{ status: 202, fault: { type: "truncated_response", after_bytes: 5 } }] }],
]) {
  test(`an unknown ${kind} option is an error`, async () => {
    const { client, requests } = fakeServer(({ method }) => method === "DELETE" ? deleted() : created("mail"));
    await assert.rejects(client.withRun(config, () => {}), {
      name: "TypeError", message: new RegExp(`^Unknown ${kind} option "${name}"`),
    });
    assert.deepEqual(requests, []);
  });
}

test("a worker attaches locally and sends with the copied generation and encoded run ID", async () => {
  const calls = [];
  const worker = connect(base + "/simulation/", {
    async fetch(url, init) {
      calls.push({ url, ...init });
      return new Response(null, { status: 409 });
    },
  });
  const handle = { run_id: "mail/1%?#", generation: 7 };
  const attached = worker.attachRun(handle);
  assert.deepEqual(calls, []);
  handle.generation = 8;
  handle.run_id = "another-run";
  const signal = new AbortController().signal;
  assert.equal((await attached.sendEmail(message, { signal })).status, 409);
  assert.equal((await attached.sendSms(sms)).status, 409);
  assert.equal(calls[0].signal, signal);
  assert.deepEqual(calls.map(call => [call.method, call.url, call.redirect, JSON.parse(call.body)]), [
    ["POST", base + "/simulation/runs/mail%2F1%25%3F%23/email", "manual", { generation: 7, message }],
    ["POST", base + "/simulation/runs/mail%2F1%25%3F%23/sms", "manual", { generation: 7, message: sms }],
  ]);
});

test("checkRun asks the server and rejects a stale, missing or malformed handle", async () => {
  const { client, requests } = fakeServer(({ path }) => path === "/runs/mail%2F1/receipts"
    ? Response.json({ run_id: "mail/1", generation: 2, receipts: [] })
    : new Response("run not found", { status: 404 }));
  assert.equal(await client.checkRun({ run_id: "mail/1", generation: 2 }), undefined);
  await assert.rejects(client.checkRun({ run_id: "mail/1", generation: 1 }),
    /SleepAPI run mail\/1 generation 1 is stale: the server has generation 2/);
  await assert.rejects(client.checkRun({ run_id: "gone", generation: 1 }),
    /Check run returned HTTP 404: run not found/);
  await assert.rejects(client.checkRun({ run_id: "..", generation: 1 }), /invalid run coordinates/);
  assert.deepEqual(requests.map(r => [r.method, r.path]), [
    ["GET", "/runs/mail%2F1/receipts"], ["GET", "/runs/mail%2F1/receipts"], ["GET", "/runs/gone/receipts"],
  ]);
});

for (const reply of [{ status: "ok" }, null, { run_id: "other", generation: 1 }, { run_id: "mail", generation: "1" }]) {
  test(`checkRun does not call ${JSON.stringify(reply)} a stale run`, async () => {
    const { client } = fakeServer(() => Response.json(reply));
    await assert.rejects(client.checkRun({ run_id: "mail", generation: 1 }),
      { message: "Check run mail got a reply that is not from SleepAPI" });
  });
}

async function connectToSilentServer(t) {
  const server = createServer(() => {}).listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => {
    server.close();
    server.closeAllConnections();
  });
  return connect(`http://127.0.0.1:${server.address().port}`);
}

test("a caller's signal ends checkRun when the server never answers", { timeout: 2_000 }, async t => {
  const client = await connectToSilentServer(t);
  await assert.rejects(client.checkRun({ run_id: "mail", generation: 1 }, { signal: AbortSignal.timeout(20) }),
    { name: "TimeoutError" });
});

test("checkRun gives up after 5 seconds by default when the server never answers", { timeout: 2_000 }, async t => {
  const client = await connectToSilentServer(t);
  // Run the default limit 100 times faster, so the test does not wait for it.
  const { timeout } = AbortSignal;
  const limits = t.mock.method(AbortSignal, "timeout", ms => timeout.call(AbortSignal, ms / 100));
  await assert.rejects(client.checkRun({ run_id: "mail", generation: 1 }), { name: "TimeoutError" });
  assert.deepEqual(limits.mock.calls.map(call => call.arguments), [[5_000]]);
});

test("each attempts list gathers its channel from every run, and receipts stay per run", async () => {
  // The email run also holds an SMS that a worker sent through the email handle.
  const captured = {
    "run-1": [
      { attempt: 1, channel: "email", status: 202, message },
      { attempt: 2, channel: "sms", status: 202, message: sms },
    ],
    "run-2": [{ attempt: 1, channel: "sms", status: 201, message: sms }],
  };
  const { client } = fakeServer(({ path, method }, n) => {
    if (path === "/runs") return created(`run-${n}`);
    if (method === "DELETE") return deleted();
    const [, , id, route] = path.split("/");
    const messages = captured[id];
    const data = route === "messages" ? { messages } : { receipts: messages.map(({ attempt }) => ({ attempt })) };
    return Response.json({ run_id: id, generation: 1, ...data });
  });
  const sequence = [{ status: 202 }, { status: 202 }];
  await client.withRun({ email: sequence, sms: sequence }, async run => {
    assert.deepEqual((await run.emailAttempts()).map(a => [a.attempt, a.message]), [[1, message]]);
    assert.deepEqual((await run.smsAttempts()).map(a => [a.attempt, a.status]), [[2, 202], [1, 201]]);
    assert.deepEqual((await run.emailReceipts()).map(r => r.attempt), [1, 2]);
    assert.deepEqual((await run.smsReceipts()).map(r => r.attempt), [1]);
  });
});

test("an SMS sent through the email handle appears in smsAttempts without an SMS sequence", async () => {
  const { client } = fakeServer(({ path, method }) => {
    if (path === "/runs") return created("mail");
    if (method === "DELETE") return deleted();
    return Response.json({ run_id: "mail", generation: 1,
      messages: [{ attempt: 1, channel: "sms", status: 202, message: sms }] });
  });
  await client.withRun({ email: [{ status: 202 }] }, async run => {
    assert.deepEqual(await run.emailAttempts(), []);
    assert.deepEqual((await run.smsAttempts()).map(a => a.message), [sms]);
  });
});

test("handles exported by an owner are independent and scoped to the callback", async () => {
  const { client } = fakeServer(({ method }, n) => method === "POST" ? created(`run-${n}`) : deleted());
  let handle;
  await client.withRun({ email: [{ status: 200 }], sms: [{ status: 202 }] }, run => {
    handle = run.handle;
    const exported = handle("email");
    assert.deepEqual(JSON.parse(JSON.stringify(exported)), { run_id: "run-1", generation: 1 });
    exported.run_id = "changed";
    assert.deepEqual(handle("email"), { run_id: "run-1", generation: 1 });
    assert.deepEqual(handle("sms"), { run_id: "run-2", generation: 1 });
  });
  assert.throws(() => handle("email"), /closed/);
  await client.withRun({ email: [{ status: 200 }] }, run => {
    assert.throws(() => run.handle("sms"), /Configure a sms sequence/);
  });
});

test("attach rejects malformed handles before attempting any request", () => {
  const { client, requests } = fakeServer(() => assert.fail("unexpected request"));
  for (const handle of [null, {}, { run_id: "..", generation: 1 }, { run_id: ".", generation: 1 },
    { run_id: "", generation: 1 }, { run_id: ".\r.", generation: 1 }, { run_id: "mail", generation: 0 },
    { run_id: "mail", generation: Number.MAX_SAFE_INTEGER + 1 }, { run_id: "mail", generation: "1" }]) {
    assert.throws(() => client.attachRun(handle), /invalid run coordinates/);
  }
  assert.deepEqual(requests, []);
});

test("a dropped send rejects exactly once and receipt inspection remains available", async () => {
  const lost = new TypeError("fetch failed");
  const { client, requests } = fakeServer(({ path, method }) => {
    if (path === "/runs") return created("mail");
    if (method === "DELETE") return deleted();
    if (path === "/runs/mail/email") throw lost;
    assert.equal(path, "/runs/mail/receipts");
    return Response.json({ run_id: "mail", generation: 1,
      receipts: [{ attempt: 1, outcome: "fault_injected", provider_accepted: true }] });
  });
  await client.withRun({ email: [{ status: 202, fault: "accept_then_drop" }] }, async run => {
    await assert.rejects(run.sendEmail(message), error => error === lost);
    await assert.rejects(run.sendSms(sms), /Configure a sms sequence/);
    assert.equal((await run.emailReceipts())[0].provider_accepted, true);
  });
  assert.equal(requests.filter(r => r.path.endsWith("/email")).length, 1);
  assert.deepEqual(requests[0].json.sequence[0].fault, { type: "accept_then_drop" });
});

test("a rejected second configuration releases the first run", async () => {
  const { client, requests } = fakeServer(({ method }, n) => {
    if (method === "DELETE") return deleted();
    return n === 1 ? created("mail") : new Response("invalid sequence", { status: 422 });
  });
  await assert.rejects(client.withRun({ email: [{ status: 200 }], sms: [] }, () => {
    assert.fail("callback ran after failed setup");
  }), /Create sms run returned HTTP 422/);
  assert.deepEqual(requests.at(-1), { path: "/runs/mail", method: "DELETE" });
});

test("callback and cleanup errors both surface and cleanup continues across channels", async () => {
  const { client, requests } = fakeServer(({ path }, n) => {
    if (path === "/runs") return created(String(n));
    if (path === "/runs/1") return new Response("unavailable", { status: 500 });
    return new Response(null, { status: 404 });
  });
  const applicationError = new Error("worker failure");
  await assert.rejects(client.withRun({ email: [{ status: 200 }], sms: [{ status: 200 }] }, () => {
    throw applicationError;
  }), error => {
    assert.ok(error instanceof AggregateError);
    assert.equal(error.errors.length, 2);
    assert.equal(error.errors[0], applicationError);
    assert.match(error.errors[1].message, /Delete run returned HTTP 500/);
    return true;
  });
  assert.deepEqual(requests.at(-1), { path: "/runs/2", method: "DELETE" });
});

test("a diagnostic snapshot for a different generation fails", async () => {
  const { client } = fakeServer(({ path, method }) => {
    if (path === "/runs") return created("mail");
    if (method === "DELETE") return deleted();
    return Response.json({ run_id: "mail", generation: 2, messages: [] });
  });
  await assert.rejects(client.withRun({ email: [{ status: 200 }] }, run => run.emailAttempts()),
    /Unexpected SleepAPI messages snapshot/);
});

test("welcome worker applies its retry policy and defers ambiguous sends", async () => {
  const waits = [];
  const sent = [];
  const worker = createWelcomeEmailWorker({
    async sendEmail(email) {
      sent.push(email);
      if (sent.length === 1) return new Response(null, { status: 429, headers: { "Retry-After": "1" } });
      if (sent.length === 2) return Response.json({ id: "welcome" }, { status: 202 });
      throw new TypeError("fetch failed");
    },
    wait: async delay => waits.push(delay),
  });
  const user = { email: "ada@example.test", name: "Ada" };
  assert.deepEqual(await worker.process(user), { state: "accepted", id: "welcome" });
  assert.deepEqual(waits, [1000]);
  assert.deepEqual(sent[0], sent[1]);
  assert.deepEqual(await worker.process(user), { state: "needs_reconciliation" });
  assert.equal(sent.length, 3);
});

test("invalid run coordinates stop setup before any send or cleanup using them", async () => {
  for (const [run_id, generation] of [[".", 1], ["..", 1], ["mail", 0], ["mail", -1]]) {
    const { client, requests } = fakeServer(() => Response.json({ run_id, generation }, { status: 201 }));
    await assert.rejects(client.withRun({ email: [{ status: 202 }] }, () => {
      assert.fail("unexpected callback");
    }), /invalid run coordinates/);
    assert.deepEqual(requests.map(r => [r.method, r.path]), [["POST", "/runs"]]);
  }
});

test("incomplete or unidentifiable acknowledgements are deferred after one send", async () => {
  const brokenBody = new ReadableStream({ start(stream) { stream.error(new TypeError("incomplete body")); } });
  for (const response of [
    new Response(brokenBody, { status: 202 }),
    Response.json({}, { status: 202 }),
    Response.json(null, { status: 202 }),
  ]) {
    let sends = 0;
    const worker = createWelcomeEmailWorker({ sendEmail: async () => { sends++; return response; } });
    assert.deepEqual(await worker.process({ name: "Ada", email: message.to }), { state: "needs_reconciliation" });
    assert.equal(sends, 1);
  }
});

test("the welcome worker does not retry early when Retry-After exceeds its timer range", async () => {
  let sends = 0;
  const worker = createWelcomeEmailWorker({
    async sendEmail() {
      sends++;
      return new Response(null, { status: 429, headers: { "Retry-After": "2147484" } });
    },
    wait() { assert.fail("would overflow the JavaScript timer"); },
  });
  assert.deepEqual(await worker.process({ name: "Ada", email: message.to }), { state: "rejected", status: 429 });
  assert.equal(sends, 1);
});
