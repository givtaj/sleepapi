import { SendEmailCommand, SESv2Client } from "@aws-sdk/client-sesv2";
Object.assign(process.env, { AWS_REGION: "us-east-1", AWS_ACCESS_KEY_ID: "test", AWS_SECRET_ACCESS_KEY: "test",
  AWS_ENDPOINT_URL_SESV2: "http://127.0.0.1:3000/runs/x/providers/latest/ses" });
const client = new SESv2Client();
// Stops before anything is signed or sent.
client.middlewareStack.add(() => async ({ request }) => {
  console.log(request.hostname === "127.0.0.1" ? "reads the variable" : `IGNORES the variable, ${request.hostname}`);
  process.exit();
}, { step: "build", priority: "low" });
await client.send(new SendEmailCommand({ FromEmailAddress: "a@example.com", Destination: { ToAddresses: ["b@example.com"] },
  Content: { Simple: { Subject: { Data: "s" }, Body: { Text: { Data: "t" } } } } }));
