import assert from "node:assert/strict";
import { Resend } from "resend";
import twilio from "twilio";
import { connect } from "../../packages/client/index.js";

const base = new URL(process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000");
if (base.protocol !== "http:" || !["127.0.0.1", "localhost", "[::1]"].includes(base.hostname)) {
  throw new Error("Point SLEEPAPI_BASE_URL at a local SleepAPI HTTP listener.");
}

const email = { from: "sender@example.test", to: "reader@example.test", subject: "Receipt", text: "Order #12" };
const sms = { from: "+15005550006", to: "+15005550009", body: "Order #12 & shipping + tax" };
const emailId = "00000000-0000-4000-8000-000000000001";
const accountSid = "AC" + "0".repeat(32);
const smsSid = "SM" + "0".repeat(32);

// Each SDK decodes its provider's response shape. Supply those exact fields in fixtures.
await connect(base).withRun({
  email: [
    { status: 429, durationMs: 0, retryAfterSeconds: 1,
      body: { name: "rate_limit_exceeded", statusCode: 429, message: "Retry later" } },
    { status: 200, durationMs: 0, body: { id: emailId } },
  ],
  sms: [
    { status: 400, durationMs: 0, body: { code: 21211, status: 400, message: "Invalid recipient" } },
    { status: 201, durationMs: 0, body: { sid: smsSid, status: "queued", ...sms } },
  ],
}, async (run) => {
  const resend = new Resend("re_synthetic", { baseUrl: run.providerBaseUrl("resend") });
  const messaging = twilio(accountSid, "synthetic-token", { region: "", edge: "" });
  messaging.api.baseUrl = run.providerBaseUrl("twilio");

  const rejected = await resend.emails.send(email);
  assert.equal(rejected.error?.name, "rate_limit_exceeded");
  assert.equal(rejected.headers["retry-after"], "1");
  const accepted = await resend.emails.send(email);
  assert.equal(accepted.error, null);
  assert.equal(accepted.data.id, emailId);

  await assert.rejects(messaging.messages.create(sms), { status: 400, code: 21211 });
  const queued = await messaging.messages.create(sms);
  assert.equal(queued.sid, smsSid);
  assert.equal(queued.status, "queued");

  const emailAttempts = await run.emailAttempts();
  const smsAttempts = await run.smsAttempts();
  assert.deepEqual(emailAttempts.map(({ status }) => status), [429, 200]);
  assert.deepEqual(smsAttempts.map(({ status }) => status), [400, 201]);
  for (const attempt of emailAttempts) {
    assert.deepEqual(attempt.message, { to: email.to, subject: email.subject, text: email.text });
  }
  for (const attempt of smsAttempts) {
    assert.deepEqual(attempt.message, { to: sms.to, text: sms.body });
  }
});

console.log("Passed: Resend 429 → 200, Twilio 400 → 201, all four local submissions matched.");
