import assert from "node:assert/strict";
import test from "node:test";
import { connect } from "../../packages/client/index.js";
import { welcomeRetrySequence } from "./welcome-scenario.mjs";
import { createWelcomeEmailWorker } from "./worker.mjs";

test("one welcome job honors Retry-After and retries the same email exactly once", async () => {
  const api = connect(process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000");
  await api.withRun({ email: welcomeRetrySequence(3) }, async run => {
    // Both sends use HTTP. Only the worker's clock is simulated.
    let elapsedMs = 0;
    const sentAtMs = [];
    const worker = createWelcomeEmailWorker({
      sendEmail(message) {
        sentAtMs.push(elapsedMs);
        return run.sendEmail(message);
      },
      async wait(milliseconds) {
        await Promise.resolve();
        elapsedMs += milliseconds;
      },
    });

    const result = await worker.process({ name: "Ada", email: "ada@example.test" });

    assert.deepEqual(result, { state: "accepted", id: "email_123" });
    assert.deepEqual(sentAtMs, [0, 3000]);
    const message = {
      to: "ada@example.test",
      subject: "Welcome, Ada!",
      text: "Hello Ada, your account is ready.",
    };
    const attempts = await run.emailAttempts();
    assert.deepEqual(attempts.map(a => a.status), [429, 202]);
    assert.deepEqual(attempts.map(a => a.message), [message, message]);
  });
});

test("the welcome worker defers a truncated acknowledgement after one submission", async () => {
  const api = connect(process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000");
  const truncated = {
    status: 202,
    durationMs: 0,
    body: { id: "email_123" },
    fault: { type: "truncated_response", afterBytes: 3 },
  };
  await api.withRun({ email: [truncated] }, async run => {
    const worker = createWelcomeEmailWorker({ sendEmail: run.sendEmail });
    const result = await worker.process({ name: "Ada", email: "ada@example.test" });
    assert.deepEqual(result, { state: "needs_reconciliation" });
    assert.equal((await run.emailAttempts()).length, 1);
    const [receipt] = await run.emailReceipts();
    assert.equal(receipt.outcome, "fault_injected");
    assert.equal(receipt.injected_body_bytes, 3);
  });
});
