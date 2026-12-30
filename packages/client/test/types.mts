import { connect, type AttachedSender, type Email, type RunHandle, type SleepApi } from "@sleepapi/client";

async function exerciseTypes(client: SleepApi, message: Email): Promise<string> {
  return client.withRun({
    email: [{ status: 202, body: { id: "email_123" } }],
    sms: [{ status: 202, fault: "accept_then_drop" }],
  }, async run => {
    const handle: RunHandle = run.handle("email");
    const checked: Promise<void> = client.checkRun(handle);
    await checked;
    await client.checkRun(handle, { signal: AbortSignal.timeout(1_000) });
    const sender: AttachedSender = client.attachRun(handle);
    const response: Response = await sender.sendEmail(message, { signal: new AbortController().signal });
    // @ts-expect-error The owner inspects captured attempts.
    await sender.emailAttempts();
    const { subject } = (await run.emailAttempts())[0].message;
    await run.sendSms({ to: "+12025550123", text: subject });
    const accepted: boolean | undefined = (await run.smsReceipts())[0].provider_accepted;
    const base: string = run.providerBaseUrl("twilio") + run.providerBaseUrl("sns");
    // @ts-expect-error Email envelopes require a subject.
    await run.sendEmail({ to: "ada@example.test", text: "Welcome!" });
    return `${response.status} ${accepted} ${base}`;
  });
}

void exerciseTypes;
const client: SleepApi = connect(new URL("http://127.0.0.1:3000"));
void client;
