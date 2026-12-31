// What each SDK makes of a step with only `retryAfterSeconds`, with main's client and with the repaired one.
import { Resend } from "resend";
import twilio from "twilio";
import { SendEmailCommand, SESv2Client } from "@aws-sdk/client-sesv2";
import { PublishCommand, SNSClient } from "@aws-sdk/client-sns";

const base = "http://127.0.0.1:3000";
const made = { region: "us-east-1", credentials: { accessKeyId: "test", secretAccessKey: "test" } };
const ses = (run, more) => new SESv2Client({ endpoint: run.providerBaseUrl("ses"), ...made, ...more }).send(new SendEmailCommand({
  FromEmailAddress: "sender@example.com", Destination: { ToAddresses: ["reader@example.com"] },
  Content: { Simple: { Subject: { Data: "Receipt" }, Body: { Text: { Data: "Order #12" } } } },
}));
const sns = (run, more) => new SNSClient({ endpoint: run.providerBaseUrl("sns"), ...made, ...more })
  .send(new PublishCommand({ PhoneNumber: "+12025550123", Message: "Order #12" }));
const report = async (label, call) => {
  const from = performance.now();
  const seen = await call().then(value => ({ ok: value }), error => ({ threw: {
    name: error.name, message: error.message.split("\n")[0], status: error.status, code: error.code, http: error.$metadata?.httpStatusCode, attempts: error.$metadata?.attempts } }));
  console.log(label.padEnd(24), JSON.stringify(seen), `${Math.round((performance.now() - from) / 100) / 10}s`);
};

for (const file of ["index.js", "repaired.js"]) {
  const { connect } = await import(`../../packages/client/${file}`);
  for (const status of [429, 503]) {
    console.log(`\n== ${file}, status ${status}`);
    const refused = { status, durationMs: 0, retryAfterSeconds: 1 };
    const steps = [refused, refused, { status: 200, durationMs: 0 }];
    await connect(base).withRun({ email: [refused], sms: [refused] }, async run => {
      await report("Resend", async () => {
        const { data, error } = await new Resend("re_synthetic", { baseUrl: run.providerBaseUrl("resend") })
          .emails.send({ from: "sender@example.test", to: "reader@example.test", subject: "Receipt", text: "Order #12" });
        return { data, error };
      });
      await report("Twilio", async () => {
        const client = twilio("AC" + "0".repeat(32), "synthetic-token", { region: "", edge: "" });
        client.api.baseUrl = run.providerBaseUrl("twilio");
        return (await client.messages.create({ from: "+15005550006", to: "+15005550009", body: "Order #12" })).sid;
      });
    });
    await connect(base).withRun({ email: [refused], sms: [refused] }, async run => {
      await report("SES, one attempt", async () => (await ses(run, { maxAttempts: 1 })).$metadata.attempts);
      await report("SNS, one attempt", async () => (await sns(run, { maxAttempts: 1 })).$metadata.attempts);
    });
    await connect(base).withRun({ email: steps, sms: steps }, async run => {
      await report("SES, its own settings", async () => ({ attempts: (await ses(run)).$metadata.attempts }));
      await report("SNS, its own settings", async () => ({ attempts: (await sns(run)).$metadata.attempts }));
    });
  }
}
