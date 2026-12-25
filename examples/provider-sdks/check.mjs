import { mkdtempSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SendEmailCommand, SESv2Client } from "@aws-sdk/client-sesv2";
import { PublishCommand, SNSClient } from "@aws-sdk/client-sns";
import { connect } from "../../packages/client/index.js";
const code = { region: "us-east-1", credentials: { accessKeyId: "test", secretAccessKey: "test" } };
const email = () => new SendEmailCommand({ FromEmailAddress: "a@example.com", Destination: { ToAddresses: ["b@example.com"] },
  Content: { Simple: { Subject: { Data: "s" }, Body: { Text: { Data: "t" } } } } });
const sms = () => new PublishCommand({ PhoneNumber: "+12025550123", Message: "Hi" });
const ses = (run, more) => new SESv2Client({ ...code, endpoint: run.providerBaseUrl("ses"), ...more }).send(email());
const sns = (run, more) => new SNSClient({ ...code, endpoint: run.providerBaseUrl("sns"), ...more }).send(sms());
const say = (promise) => { const t = Date.now(); return promise.then(
  (a) => `ok, attempts ${a.$metadata.attempts}, waited ${Math.round(a.$metadata.totalRetryDelay)} ms, took ${Date.now() - t} ms`,
  (e) => `ERROR ${e.name}: ${String(e.message).split("\n")[0]} | status ${e.$metadata?.httpStatusCode}, attempts ${e.$metadata?.attempts}, took ${Date.now() - t} ms`); };
const api = connect("http://127.0.0.1:3000"); const ok = { status: 200, durationMs: 0 };
for (const [name, channel, send, list] of [["SES", "email", ses, "emailAttempts"], ["SNS", "sms", sns, "smsAttempts"]]) {
  await api.withRun({ [channel]: [{ status: 429, durationMs: 0, retryAfterSeconds: 2 }, ok] }, async (run) => {
    console.log(`${name}, 429 with only retryAfterSeconds 2:`, await say(send(run)), JSON.stringify((await run[list]()).map((a) => a.status)));
  });
  await api.withRun({ [channel]: [{ status: 429, durationMs: 0, retryAfterSeconds: 2 }, ok] }, async (run) => {
    console.log(`${name}, the same with one attempt:`, await say(send(run, { maxAttempts: 1 })));
  });
}
await api.withRun({ email: [{ status: 429, durationMs: 0, retryAfterSeconds: 30, body: { __type: "TooManyRequestsException", message: "slow" } }, ok] }, async (run) => {
  console.log("SES, Retry-After 30:", await say(ses(run)));
});
await api.withRun({ email: [{ status: 200, durationMs: 1500 }, ok] }, async (run) => {
  console.log("SES, requestTimeout 300 alone, reply after 1500 ms:", await say(ses(run, { requestHandler: { requestTimeout: 300 } })));
});
await api.withRun({ email: [{ status: 200, durationMs: 10_000 }, ok] }, async (run) => {
  console.log("SES, socketTimeout 300, reply after 10 s:", await say(ses(run, { requestHandler: { socketTimeout: 300 } })), (await run.emailAttempts()).length, "emails");
});
await api.withRun({ email: [{ ...ok, fault: "accept_then_drop" }, ok] }, async (run) => {
  Object.assign(process.env, { AWS_REGION: "us-east-1", AWS_ACCESS_KEY_ID: "test", AWS_SECRET_ACCESS_KEY: "test", AWS_ENDPOINT_URL_SESV2: run.providerBaseUrl("ses") });
  console.log("SES, everything from the environment, lost reply:", await say(new SESv2Client().send(email())), (await run.emailAttempts()).length, "emails");
});
// Which key does a request carry? A server of our own looks.
let key; const server = createServer((request, response) => { key = /Credential=([^/]+)/.exec(request.headers.authorization)?.[1];
  request.resume().on("end", () => { response.setHeader("content-type", "application/json"); response.end('{"MessageId":"x"}'); }); });
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const file = join(mkdtempSync(join(tmpdir(), "aws-")), "credentials");
writeFileSync(file, "[work]\naws_access_key_id = key-of-the-profile\naws_secret_access_key = made-up\n");
Object.assign(process.env, { AWS_ENDPOINT_URL_SESV2: `http://127.0.0.1:${server.address().port}`, AWS_SHARED_CREDENTIALS_FILE: file, AWS_CONFIG_FILE: "/dev/null", AWS_ACCESS_KEY_ID: "key-of-the-variables" });
await new SESv2Client().send(email()); console.log("keys in the variables:", key);
process.env.AWS_PROFILE = "work"; await new SESv2Client().send(email()); console.log("and AWS_PROFILE set:", key);
await new SESv2Client(code).send(email()); console.log("and keys in the code:", key); delete process.env.AWS_PROFILE;
server.close();
process.env.AWS_IGNORE_CONFIGURED_ENDPOINT_URLS = "true"; const client = new SESv2Client();
client.middlewareStack.add(() => async ({ request }) => { console.log("AWS_IGNORE_CONFIGURED_ENDPOINT_URLS=true:", request.hostname); process.exit(); }, { step: "build", priority: "low" });
await client.send(email());
