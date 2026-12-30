// The AWS SDK repeats a failed request by itself, so one call can send two messages.
import assert from "node:assert/strict";
import { MessageRejected, SendEmailCommand, SESv2Client } from "@aws-sdk/client-sesv2";
import { PublishCommand, SNSClient } from "@aws-sdk/client-sns";
import { connect } from "../../packages/client/index.js";

const base = new URL(process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000");
if (base.protocol !== "http:" || !["127.0.0.1", "localhost", "[::1]"].includes(base.hostname)) {
  throw new Error("Point SLEEPAPI_BASE_URL at a local SleepAPI HTTP listener.");
}
// Releases up to alpha.11 answer the AWS addresses with 404. Newer ones accept only POST: 405.
if ((await fetch(new URL("/runs/any/providers/latest/sns", base))).status === 404) {
  // CI sets this: it tests the server of this checkout, which must have them.
  assert(!process.env.SLEEPAPI_REQUIRE_AWS, "This server does not have the AWS addresses.");
  console.log("Skipped: the AWS SDKs need a SleepAPI release after alpha.11.");
  process.exit();
}

// The email client gets its address and its made-up keys in the code.
function sendEmail(run, settings) {
  const client = new SESv2Client({
    endpoint: run.providerBaseUrl("ses"),
    region: "us-east-1",
    credentials: { accessKeyId: "test", secretAccessKey: "test" },
    ...settings,
  });
  return client.send(new SendEmailCommand({
    FromEmailAddress: "sender@example.com",
    Destination: { ToAddresses: ["reader@example.com"] },
    Content: { Simple: { Subject: { Data: "Receipt" }, Body: { Text: { Data: "Order #12" } } } },
  }));
}

// The SMS client gets them from the environment, so its code names none of them.
Object.assign(process.env, {
  AWS_REGION: "us-east-1",
  AWS_ACCESS_KEY_ID: "test",
  AWS_SECRET_ACCESS_KEY: "test",
  // Your own AWS settings must not turn the address off.
  AWS_IGNORE_CONFIGURED_ENDPOINT_URLS: "false",
});
// A profile would win over the made-up keys.
delete process.env.AWS_PROFILE;

function sendSms(run) {
  process.env.AWS_ENDPOINT_URL_SNS = run.providerBaseUrl("sns");
  const client = new SNSClient();
  return client.send(new PublishCommand({ PhoneNumber: "+12025550123", Message: "Order #12 & tax" }));
}

const api = connect(base);
const accepted = { status: 200, durationMs: 0 };
const replyLost = { ...accepted, fault: "accept_then_drop" };
const statuses = (attempts) => attempts.map(({ status }) => status);

// One call, two messages: the first reply got lost, and the SDK sent the request again.
await api.withRun({ email: [replyLost, accepted], sms: [replyLost, accepted] }, async (run) => {
  const email = await sendEmail(run);
  assert.equal(email.MessageId, `${run.handle("email").run_id}-1-2`);
  assert.equal(email.$metadata.attempts, 2);
  const emails = await run.emailAttempts();
  assert.equal(emails.length, 2);
  for (const { message } of emails) {
    assert.deepEqual(message, {
      from: "sender@example.com", to: "reader@example.com", subject: "Receipt", text: "Order #12",
    });
  }

  const sms = await sendSms(run);
  assert.equal(sms.MessageId, `${run.handle("sms").run_id}-1-2`);
  assert.equal(sms.$metadata.attempts, 2);
  const texts = await run.smsAttempts();
  assert.equal(texts.length, 2);
  for (const { message } of texts) {
    assert.deepEqual(message, { to: "+12025550123", text: "Order #12 & tax" });
  }
});

// With one attempt only, the call fails although the email went out.
await api.withRun({ email: [replyLost, accepted] }, async (run) => {
  await assert.rejects(sendEmail(run, { maxAttempts: 1 }), { name: "TimeoutError" });
  assert.equal((await run.emailAttempts()).length, 1);
});

// The SDK waits for the second that Retry-After names, and sends again.
await api.withRun({
  email: [{ status: 429, durationMs: 0 }, accepted],
  sms: [{ status: 429, durationMs: 0 }, accepted],
}, async (run) => {
  for (const sent of await Promise.all([sendEmail(run), sendSms(run)])) {
    assert.equal(sent.$metadata.attempts, 2);
    assert.ok(sent.$metadata.totalRetryDelay > 900);
  }
  assert.deepEqual(statuses(await run.emailAttempts()), [429, 200]);
  assert.deepEqual(statuses(await run.smsAttempts()), [429, 200]);
});

// After three requests the SDK gives up, with AWS's name for the error.
const unavailable = Array(3).fill({ status: 503, durationMs: 0 });
await api.withRun({ email: unavailable, sms: unavailable }, async (run) => {
  await Promise.all([sendEmail(run), sendSms(run)].map((call) => assert.rejects(call, (error) => {
    assert.equal(error.name, "ServiceUnavailable");
    assert.equal(error.$metadata.attempts, 3);
    return true;
  })));
  assert.deepEqual(statuses(await run.emailAttempts()), [503, 503, 503]);
  assert.deepEqual(statuses(await run.smsAttempts()), [503, 503, 503]);
});

// The program's own time limit ends the wait for a late reply. That email went out as well.
await api.withRun({ email: [{ status: 200, durationMs: 10_000 }, accepted] }, async (run) => {
  const requestHandler = { requestTimeout: 500, throwOnRequestTimeout: true };
  const sent = await sendEmail(run, { requestHandler });
  assert.equal(sent.$metadata.attempts, 2);
  assert.equal((await run.emailAttempts()).length, 2);
});

// One request more than the script has steps: the SDK shows SleepAPI's own sentence.
await api.withRun({ email: [accepted], sms: [accepted] }, async (run) => {
  for (const send of [sendEmail, sendSms]) {
    await send(run);
    await assert.rejects(send(run), {
      name: "sequence_exhausted",
      message: "sequence exhausted; reset the run before retrying",
    });
  }
});

// The script can answer with any AWS error, and the program gets it with its own type.
await api.withRun({
  email: [{ status: 400, durationMs: 0,
    body: { __type: "MessageRejected", message: "Email address is not verified." } }],
}, async (run) => {
  await assert.rejects(sendEmail(run), (error) => {
    assert.ok(error instanceof MessageRejected);
    assert.equal(error.message, "Email address is not verified.");
    return true;
  });
});

console.log("Passed: the AWS SDK repeated by itself, and SleepAPI showed each email and SMS it sent.");
