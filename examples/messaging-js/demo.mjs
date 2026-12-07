import assert from "node:assert/strict";
import { connect } from "../../packages/client/index.js";
import { createWelcomeEmailWorker } from "./worker.mjs";
import { welcomeRetrySequence } from "./welcome-scenario.mjs";

const client = connect(process.argv[2] ?? process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000");
const user = { name: "Ada", email: "ada@example.test" };
const email = {
  to: user.email,
  subject: "Welcome, Ada!",
  text: "Hello Ada, your account is ready.",
};
const sms = { to: "+12025550123", text: "Your test code is 123456." };

await client.withRun({
  email: welcomeRetrySequence(),
  sms: [{ status: 202, body: { id: "sms_123" }, durationMs: 0 }],
}, async run => {
  const worker = createWelcomeEmailWorker({ sendEmail: run.sendEmail });
  assert.deepEqual(await worker.process(user), { state: "accepted", id: "email_123" });
  const attempts = await run.emailAttempts();
  assert.deepEqual(attempts.map(a => a.status), [429, 202]);
  assert.deepEqual(attempts.map(a => a.message), [email, email]);
  console.log("Welcome email to ada@example.test: HTTP 429, one-second retry, HTTP 202 (email_123).");

  const response = await run.sendSms(sms);
  assert.equal(response.status, 202);
  assert.deepEqual(await response.json(), { id: "sms_123" });
  const smsAttempts = await run.smsAttempts();
  assert.deepEqual(smsAttempts.map(a => a.message), [sms]);
  console.log("SMS sender received 202. SleepAPI captured the expected recipient and text.");
});

await client.withRun({
  email: [{ status: 202, fault: "accept_then_drop", durationMs: 0 }],
}, async run => {
  const worker = createWelcomeEmailWorker({ sendEmail: run.sendEmail });
  assert.deepEqual(await worker.process(user), { state: "needs_reconciliation" });
  assert.deepEqual((await run.emailAttempts()).map(a => a.message), [email]);
  const receipts = await run.emailReceipts();
  assert.equal(receipts.length, 1);
  assert.equal(receipts[0].outcome, "fault_injected");
  assert.equal(receipts[0].provider_accepted, true);
  console.log("SleepAPI accepted the email and dropped the reply. The worker deferred reconciliation after one send.");
});
