import { connect } from "../../packages/client/index.js";

const field = id => document.getElementById(id);
const form = field("form");
const channel = field("channel");
const status = field("status");
const submit = field("submit");
const details = field("details");
const observations = field("observations");
const sequences = {
  retry: [{ status: 429, retryAfterSeconds: 1 }, { status: 202 }],
  accepted: [{ status: 202 }],
  lost: [{ status: 202, fault: "accept_then_drop" }],
};

let client;
try {
  const { createEmbeddedFetch, embeddedBaseUrl } = await import("../../portable/js/embedded.js");
  client = connect(embeddedBaseUrl, { fetch: await createEmbeddedFetch() });
  status.textContent = "Ready to simulate.";
  submit.disabled = false;
} catch (error) {
  status.textContent = "Could not load WebAssembly. Build portable/js/build.sh and serve this checkout over HTTP.";
  console.error(error);
}

channel.addEventListener("change", () => {
  const isEmail = channel.value === "email";
  field("subject-label").hidden = !isEmail;
  field("subject").disabled = !isEmail;
  field("recipient").value = isEmail ? "ada@example.test" : "+12025550123";
});

function observe(text) {
  const item = document.createElement("li");
  item.textContent = text;
  observations.append(item);
}

form.addEventListener("submit", async event => {
  event.preventDefault();
  if (submit.disabled) return;
  const kind = channel.value;
  const config = sequences[field("scenario").value];
  const message = { to: field("recipient").value, text: field("message").value };
  if (kind === "email") message.subject = field("subject").value;
  submit.disabled = true;
  details.hidden = true;
  observations.replaceChildren();
  status.textContent = "Sending…";
  try {
    await client.withRun({ [kind]: config }, async run => {
      const send = kind === "email" ? run.sendEmail : run.sendSms;
      // This example worker retries a single rate limit. A missing reply stays ambiguous.
      for (let attempt = 1; attempt <= 2; attempt++) {
        let response;
        try {
          response = await send(message);
        } catch {
          observe("The sender received no reply and deferred reconciliation.");
          break;
        }
        observe(`Attempt ${attempt} returned HTTP ${response.status}.`);
        await response.arrayBuffer();
        if (response.status !== 429 || attempt === 2) break;
        const seconds = Number(response.headers.get("retry-after"));
        observe(`The worker waits ${seconds} second before retrying.`);
        await new Promise(resolve => setTimeout(resolve, seconds * 1000));
      }
      const messages = kind === "email" ? await run.emailAttempts() : await run.smsAttempts();
      const receipts = kind === "email" ? await run.emailReceipts() : await run.smsReceipts();
      if (receipts.some(r => r.provider_accepted === true)) {
        observe("The simulator recorded acceptance before losing the reply.");
      }
      const channelName = kind === "email" ? "email" : "SMS";
      status.textContent = `${messages.length} ${channelName} submission${messages.length === 1 ? "" : "s"} captured.`;
      field("capture").textContent = JSON.stringify({ messages, receipts }, null, 2);
      details.hidden = false;
    });
  } catch (error) {
    status.textContent = `Simulation failed. ${error.message}`;
  } finally {
    submit.disabled = false;
  }
});
