# Test an email or SMS worker with SleepAPI

Give your worker a sender that submits its normal message to SleepAPI. Configure
the provider response in the test. The worker decides whether to retry, abandon
the send, or reconcile it later. The test can then inspect the recipient, subject
and text of each submission. Use synthetic messages because the simulator retains
their content for inspection.

These features are available in the source checkout. The paths in this guide
refer to the repository root. To check a running native server, use
`python3 examples/check-capability.py --base-url http://127.0.0.1:3000 --capability run_messages`.

| Where the application runs | How to connect | What it exercises |
| --- | --- | --- |
| Rust process, with no server | Link the `sleepapi-sim` crate and inject a `MessageRun` | Typed sends, configured replies, captures and logical lost replies |
| Node, TypeScript or Rust backend | Start the native binary or build the Dockerfile and use the HTTP SDK | Real HTTP/1.1 behavior, including missing headers and truncated bodies |
| Browser or Node without a service (frozen) | Build the embedded WASM module and pass its fetch function to the JS SDK | Async sends, cancellation, retries and logical lost replies inside one process |
| Application calling a WASI HTTP host (frozen) | Serve the component with a host that reuses the same instance and point the SDK at its URL | Complete HTTP responses, delays, fixtures, and captures across requests |
| Existing Resend or Twilio integration | Set the official SDK's base URL to the configured native or Docker run. Resend's Node SDK must be version 6.12.4 or newer. | The SDK's real send request, including HTML, several recipients and media, and response parsing |
| Existing AWS integration: SES email or SNS text messages, in releases after alpha.11 | Set the [AWS SDK's endpoint](#send-with-the-aws-sdk) to the configured native or Docker run | The SDK's real send request, its own retries, and response parsing |

## Embed the library in a Rust app

In your app's `Cargo.toml`, point the dependency at this checkout. Adjust the
relative path for your project.

```toml
[dependencies]
sleepapi-sim = { path = "../sleepapi/portable" }
```

This example runs entirely inside the Rust process. Both a rejected connection
and a lost acknowledgement look like `LostReply` to the sender. The test can
check the simulator's separate acceptance record.

```rust
use sleepapi_sim::{Email, MessageRun, SendError, Step};

fn test_lost_reply() -> Result<(), SendError> {
    let mut sender = MessageRun::new(vec![Step::accept_then_drop()])?;
    let result = sender.send_email(Email {
        to: "ada@example.test".into(),
        subject: "Welcome".into(),
        text: "Hello Ada".into(),
    });

    assert_eq!(result.unwrap_err(), SendError::LostReply);
    assert_eq!(sender.attempts().len(), 1);
    assert_eq!(sender.receipts()[0].provider_accepted, Some(true));
    Ok(())
}
```

Use a separate `MessageRun` for each independent sequence. In-process sends
block the caller for the configured delay. For an async service that should use
its normal HTTP stack, depend on `sleepapi-client = { path = "../sleepapi/clients/rust" }`.
Call `SleepApi::connect(url)?`, then `api.create_run(&steps).await?`.
Each `run.send_email(&email).await?` or `run.send_sms(&sms).await?` returns a
reqwest response. Read the status, headers and body. A dropped connection
can fail the send and a truncated body can fail the subsequent body read.
Inspect `run.attempts()` and `run.receipts()` before `run.delete()`.

Run the in-process example from this checkout.

```sh
cargo run --manifest-path clients/rust/Cargo.toml --locked --example in_process
```

[In-process Rust example](../clients/rust/examples/in_process.rs) ·
[Async Rust worker](../clients/rust/examples/http_worker.rs)

## Run the Node.js and React examples

Use Node.js 22.20 or later and npm. Run the commands from the SleepAPI repository
root. Both examples send a synthetic welcome email over HTTP and share the same
worker. The test or demo selects the provider's replies. The worker decides when
to send again.

Start the server in one terminal.

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

Leave the server running on `http://127.0.0.1:3000`. To run the current source
instead, use `cargo run --locked --bin sleepapi` with Rust 1.94 or later.

### Node.js demo and retry test

In a second terminal, run the demo and the focused retry test.

```sh
node examples/messaging-js/demo.mjs
node --test examples/messaging-js/welcome-retry.test.mjs
```

The demo imports the SDK from the checkout and needs no npm install. It exercises
a rate-limited welcome email, an SMS, and a lost acknowledgement. The focused
test starts the worker **once**. It checks the retry delay, the `429 → 202`
sequence, both captured messages (recipient, subject and text), and the final
message ID. The test scripts `Retry-After: 3` and expects sends at 0 and
3,000 ms on an injected clock. Both submissions go over HTTP. Another test
truncates the body after the server sends HTTP 202. The worker defers that
send for reconciliation because it never received a complete message ID.

The example retries once when the first 429 supplies a delay in whole seconds
that fits a JavaScript timer. For a longer delay it returns the 429 to its
caller, which can schedule the work later.

Set `SLEEPAPI_BASE_URL` to use another local port in either command. The demo
also accepts the base URL as its first argument. [Node demo](../examples/messaging-js/demo.mjs) · [Welcome email retry test](../examples/messaging-js/welcome-retry.test.mjs)

### React demo

With SleepAPI still running, start the React app in a second terminal.

```sh
npm ci --prefix examples/messaging-react
npm --prefix examples/messaging-react run dev
```

Open [the local React example](http://127.0.0.1:5173/). Enter a test name and
email address and click **Send welcome email** once. The page shows HTTP 429
while the worker waits one second, then **Accepted · HTTP 202 · email_123**.
Under **Captured emails**, both attempts should show the recipient you entered
and identical subject and text. The app reads the results before deleting the run.

The Vite dev server forwards `/sleepapi` requests to SleepAPI on loopback.
For another API port, set `SLEEPAPI_BASE_URL` when starting Vite. Run
`npm --prefix examples/messaging-react run build` to build the app.
Stop the dev server with Ctrl-C when finished. [React component](../examples/messaging-react/main.jsx) · [Shared welcome worker](../examples/messaging-js/worker.mjs)

## Use SleepAPI in your application

From a JavaScript or TypeScript application, install the source package with
`npm install ../sleepapi/packages/client`. It includes ESM JavaScript and
TypeScript declarations. The example below assumes your application supplies
`createWelcomeEmailWorker`. The repository includes a runnable implementation.

```ts
import { connect } from "@sleepapi/client";

const api = connect("http://127.0.0.1:3000");
await api.withRun({
  email: [
    { status: 429, retryAfterSeconds: 1 },
    { status: 202, body: { id: "email_123" } },
    { status: 503 }, // A third step makes an accidental extra send visible.
  ],
}, async run => {
  const worker = createWelcomeEmailWorker({ sendEmail: run.sendEmail });
  await worker.process({ email: "ada@example.test", name: "Ada" });
  const attempts = await run.emailAttempts();
  expect(attempts.map(a => [a.status, a.message.to])).toEqual([
    [429, "ada@example.test"],
    [202, "ada@example.test"],
  ]);
});
```

Configure `sms: [{ status: 202 }]` and call `run.sendSms({ to, text })` for SMS.
Each configured channel gets its own sequence. A send performs one submission.
HTTP errors such as 429 arrive as ordinary Fetch responses with readable
headers. A pre-header drop rejects the promise. Tests can pass an `AbortSignal`
to a send, inspect `emailReceipts()` or `smsReceipts()`, and use `withRun` to
clean up after the callback, including on failure.

To run the Rust HTTP example against the same server:

```sh
cargo run --manifest-path clients/rust/Cargo.toml --locked --example http_worker -- http://127.0.0.1:3000
```

The welcome worker waits for the `Retry-After` delay and submits the same
message after a 429. In a separate scenario SleepAPI accepts the email and drops
the reply. The worker sees a transport error and defers reconciliation. The test
checks for one submission and a receipt with `provider_accepted: true`.
Actual delivery and duplicate suppression belong to the application or provider.

For an existing vendor integration, the example configures the official Resend
and Twilio clients with synthetic credentials and run-specific base URLs.
Response fixtures supply the provider's JSON fields. [Run the vendor SDKs](../examples/provider-sdks/README.md)

Up to alpha.11, give a failing step for Resend's SDK a `body`. With only
`retryAfterSeconds`, its body is `null`, and the SDK reports no error. Later
releases answer with an error in Resend's form. They also throw on a wrong option
name, such as `retryAfter`, which alpha.11 ignores without a word.

## Retry a Resend email with the same idempotency key

This works in releases after alpha.11. A server that supports it reports
`idempotency_keys: true` in [`/metadata`](server-metadata.md).

Resend lets a program send an `Idempotency-Key` header with each email. If a
reply gets lost and the program sends the same email again with the same key,
Resend gives the first answer again and sends no second email. The run's Resend
route does the same:

```js
const resend = new Resend("re_synthetic", { baseUrl: run.providerBaseUrl("resend") });
await resend.emails.send(email, { idempotencyKey: "order-12/receipt" });
```

The script decides what happens to each request, and the key decides whether a
success is a new email or the old answer. Every request takes the next step and
waits as long as that step says, a repeat too. A step that fails (a status
outside 2xx, or `connection_drop`) happens as written. A success step first goes
through Resend's checks, in this order:

| The key | What happens |
| --- | --- |
| is on another request that is still running | `409`, `concurrent_idempotent_requests` |
| already sent an email, with another body | `409`, `invalid_idempotent_request` |
| already sent an email, with the same body | The first answer again, with its status. No new email |
| has sent no email yet | A new email |

A fault still applies to a repeat: `accept_then_drop` loses the first answer once
more, and `truncated_response` cuts the text of its own step. A `409` from these
checks replaces the step's fixture and fault.

An empty key, or one longer than 256 characters, gets `400`,
`invalid_idempotency_key`, and uses no step. All three errors have Resend's
fields `statusCode`, `name` and `message`; the words of `message` are SleepAPI's.
The names and the order come from Resend's
[page on keys](https://resend.com/docs/dashboard/emails/idempotency-keys),
[list of errors](https://resend.com/docs/api-reference/errors) and
[article](https://resend.com/blog/engineering-idempotency-keys).

Resend's pages leave three points open. SleepAPI chose:

- **A failed step leaves the key as it was.** After a scripted `429` or `503`,
  the next try is a new email if none was sent before. Resend's article says that
  it stores the response, but not whether that includes an error, so a test should
  not rely on this.
- **"The same body" means the same JSON, whatever the order of its fields.** All
  fields count, also those SleepAPI does not capture, such as tags.
- **A success counts as sent when the client gives up while it waits.** The next
  try with the same key gets the first answer.

A key counts within one run and one generation. A reset forgets it. Resend keeps
a key for 24 hours; here it lasts until the run is reset or ends.

### See whether both sends carried the same key

Two fields in `/messages` and `/receipts` show it. Each is there only when it
applies:

| Field | Meaning |
| --- | --- |
| `idempotency_key_first_used_by` | The number of the attempt that first carried this key. Two sends with the same number carried the same key |
| `replays_attempt` | The number of the attempt that this send repeats. It was no new email |

An attempt's `status` is still the one its own step configures, except that a
send these checks refused shows `409`. A repeat therefore shows the status of
its own step, even if the first answer had another one.

All attempt routes of a run record the first field: `/http`, `/attempts`,
`/email`, `/sms` and the routes for Twilio and AWS as well. Only the Resend route
compares bodies and gives the first answer again. SleepAPI does not show the key,
which can hold personal data, and keeps only a fingerprint of it.

## Send with the AWS SDK

This works in releases after alpha.11. A program that sends email with SES
(`SendEmail` of version 2) or text messages with SNS (`Publish` to a phone
number) keeps its calls and types. In a test, only its clients change:

```js
const test = { region: "us-east-1", credentials: { accessKeyId: "test", secretAccessKey: "test" } };
const ses = new SESv2Client({ ...test, endpoint: run.providerBaseUrl("ses") });
const sns = new SNSClient({ ...test, endpoint: run.providerBaseUrl("sns") });
```

If you can't change the code, start the program with these settings:

```sh
unset AWS_PROFILE
export AWS_ENDPOINT_URL_SESV2=http://127.0.0.1:3000/runs/receipt-email/providers/latest/ses
export AWS_REGION=us-east-1
export AWS_ACCESS_KEY_ID=test
export AWS_SECRET_ACCESS_KEY=test
```

`receipt-email` is the ID of a run, for example one
[from a runs file](recovery-runs.md#load-runs-from-a-file-at-startup). For SNS,
set `AWS_ENDPOINT_URL_SNS` to the address of your SMS run, with `/sns` in place
of `/ses`. Python's SDK reads `AWS_DEFAULT_REGION` in place of `AWS_REGION`.

Always use made-up keys. If an SDK ignores the address, it calls AWS itself, and
AWS refuses a request whose access key it doesn't know
([HTTP 403](https://docs.aws.amazon.com/ses/latest/APIReference-V2/CommonErrors.html)),
so no message goes out. Three things can get in the way:

- **The older SES client.** `@aws-sdk/client-ses` and `boto3.client("ses")` use
  version 1, which SleepAPI doesn't answer. They read `AWS_ENDPOINT_URL_SES`, so
  with the settings above they call AWS itself.
- **`AWS_PROFILE`.** The JavaScript SDK prefers a profile to the two key
  variables, so it would use the profile's real keys. Keys in your code win over
  both.
- **An old SDK.** The JavaScript SDK reads the address variables since October
  2023. `@smithy/middleware-endpoint` 4.1.14, a part of it from July 2025,
  ignores them. For other languages, see
  [AWS's table](https://docs.aws.amazon.com/sdkref/latest/guide/feature-ss-endpoints.html).

### What a lost reply does

By default the JavaScript SDK makes up to three attempts, and neither operation
has an idempotency key for a repeat. So one call can send two messages. With
`accept_then_drop` as the first step and a success as the second:

| The client | The call | `/messages` shows |
| --- | --- | --- |
| The SDK's own settings | Succeeds, with `$metadata.attempts` 2 | Two emails |
| `maxAttempts: 1` | Fails with `TimeoutError` | One email, although the call failed |

Each request takes one step, the SDK's repeats too. A success gets a `MessageId`
made of the run's ID, the generation and the attempt. A failure gets AWS's name
for its status, or the nearest one, such as `TooManyRequestsException` for a
`429` from SES and `Throttled` for one from SNS. A `429` or `503` also gets
`Retry-After: 1`.

For another AWS error, write the answer yourself. SES answers in JSON:

```js
{ status: 400, body: { __type: "MessageRejected", message: "Email address is not verified." } }
```

SNS answers in XML, which takes a [fixture](response-fixtures.md) in `POST /runs`.
A step with `retryAfterSeconds` is your own answer too. The SDK still waits and
sends again, but an error that reaches your program has no AWS name unless you
write one.

### What SleepAPI refuses

These requests get `400` and use no step:

- Raw or template content. Only `Content.Simple` works. Nodemailer sends raw
  content to SES, so it doesn't work.
- An email without an address in `ToAddresses`, for example with only
  `BccAddresses`.
- `Publish` to a topic or target, and every other SNS action.

The SDK reports SleepAPI's own refusals as errors with SleepAPI's names, such as
`sequence_exhausted` for a request after the last step.

Every other request to the SES address, such as `SendBulkEmail` or one from the
older client, gets a plain `404` and uses no step. The SDKs can't read that
answer: the JavaScript SDK reports `UnknownError`, and its older client a parse
error.

A request can be up to 256 KiB. Fields that SleepAPI doesn't capture, such as
`EmailTags`, attachments or an SMS sender name, are ignored. The signature isn't
checked, and neither it nor the key appears in the messages, the receipts or the
log.

### Two traps in the JavaScript SDK

- **`requestTimeout` alone ends nothing.** It only logs a warning. Add
  `throwOnRequestTimeout: true`, or use `socketTimeout`. Without them the SDK
  gives up only after five minutes of silence. If your limit ends the wait for a
  late reply, that message was still sent, and the SDK sends another one.
- **A long `Retry-After` is cut short.** The SDK waits at most five seconds longer
  than its own pause, and then sends again.

[Runnable example with the AWS SDK](../examples/provider-sdks/aws.mjs)

## Give a separate worker an existing run

Let the test own the scenario and give the worker a sender for that run. Both
processes must reach the same SleepAPI HTTP service. Each embedded WASM instance
has its own run store.

This Node.js parent launches the example worker from the repository root.
It checks the email captures after the child exits, while the run is still open.

```js
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { connect } from "./packages/client/index.js";

const exec = promisify(execFile);
const baseUrl = process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000";
await connect(baseUrl).withRun({
  email: [
    { status: 429, retryAfterSeconds: 1 },
    { status: 202, body: { id: "email_123" } },
    { status: 503 }, // A third step makes an accidental extra send visible.
  ],
}, async run => {
  const { stdout } = await exec(process.execPath, ["examples/messaging-js/standalone-worker.mjs"], {
    env: { ...process.env, SLEEPAPI_BASE_URL: baseUrl, SLEEPAPI_RUN: JSON.stringify(run.handle("email")) },
  });
  assert.deepEqual(JSON.parse(stdout), { state: "accepted", id: "email_123" });
  const attempts = await run.emailAttempts();
  assert.deepEqual(attempts.map(a => a.status), [429, 202]);
  assert.deepEqual(attempts[0].message, attempts[1].message);
});
```

The handle contains `run_id` and `generation`, for example
`{"run_id":"run-730148226915","generation":1}`. Pass the service URL separately. A Node.js
or TypeScript worker reads the handle at startup and injects the sender into
its normal job handler. `attachRun()` makes no request, so a stale or missing
run shows only at the first send. To find it at startup, call
`checkRun(handle)` first: it resolves only if the server has that run at that
generation. It gives up after 5 seconds; passing `{ signal }` replaces that
limit.

```js
const api = connect(process.env.SLEEPAPI_BASE_URL);
const handle = JSON.parse(process.env.SLEEPAPI_RUN);
await api.checkRun(handle);
const sender = api.attachRun(handle);
const worker = createWelcomeEmailWorker({ sendEmail: sender.sendEmail });
```

A Rust worker can read the same JSON using `serde_json` and inject its sender.

```rust
use sleepapi_client::{RunHandle, SleepApi};
use std::env;

let api = SleepApi::connect(&env::var("SLEEPAPI_BASE_URL")?)?;
let handle: RunHandle = serde_json::from_str(&env::var("SLEEPAPI_RUN")?)?;
let sender = api.attach_run(handle)?;
let response = sender.send_email(&email).await?;
```

For an SMS worker, configure an `sms` sequence, pass `run.handle("sms")`, and
call `sender.sendSms(message)` or `sender.send_sms(&message).await?`. Each
handle selects one run. Email and SMS sent through the same handle consume its
steps in admission order. In JavaScript, `emailAttempts()` and `smsAttempts()`
return the named channel's captures from every run in the test, the email run
first, so an SMS sent through the email handle appears in `smsAttempts()`.
A send after a run's last scripted step gets HTTP 409 and is in neither list.
To catch an extra send, script one step more than your worker should use.
Attempt numbers count admissions on each run. `emailReceipts()` and
`smsReceipts()` include all admissions on that channel's run.

In JavaScript, wait for the worker and inspect its submissions before the
`withRun` callback settles and cleans up. A Rust parent can call
`api.create_run(&steps).await?`, serialize `run.handle()` with `serde_json`,
and call `run.delete().await?` after the worker finishes and the test inspects
the captures. A native reset advances the generation, so a send using the old
handle gets HTTP 409. In releases after alpha.11,
[`error.reason`](recovery-runs.md#limits-and-errors) tells it from the 409 after
the last scripted step. An expired or deleted run returns HTTP 404. Runs the
clients create get random IDs, so a handle kept from before a server restart
also gets HTTP 404. Discard handles when the server restarts.

With the server running and Node.js and Cargo installed, run the acceptance
test. It launches a Node.js worker and a Rust worker in separate child
processes and checks the welcome email retry for each.

```sh
node --test examples/messaging-js/separate-worker.test.mjs
```

[Acceptance test](../examples/messaging-js/separate-worker.test.mjs) ·
[Node.js worker](../examples/messaging-js/standalone-worker.mjs) ·
[Rust worker](../clients/rust/examples/http_worker.rs)

## Run in a browser or WASI host

> **Frozen.** The WebAssembly build, WASI component and playground keep working
> and stay tested, but get no new features for now. New messaging features land
> in the native server first. See [Project status](../README.md#project-status).

Build the embedded module once, then serve these files from the repository root.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.125 --locked
sh portable/js/build.sh
python3 -m http.server 8000 --bind 127.0.0.1
```

Open the [local messaging playground](http://127.0.0.1:8000/examples/messaging-playground/).
Choose email or SMS, set the recipient and text, then run a scenario. The page
shows what the sender observed and lets you expand the captured messages and
receipts. The static server serves the page and module. The simulator runs in
the tab.

The same SDK works with an injected fetch in Node. For an HTTP component, build
`wasm32-wasip2` and use the documented shared-instance `jco serve` command.
Creating a fresh component instance for every request loses the previous run.
The WASI implementation rejects socket-fault configurations with HTTP 422.
To run the Rust HTTP example against it, append `--responses-only` after the
base URL. Use explicit response fixtures when an application depends on the
response body across runtimes. The portable engine supplies a smaller default
JSON body. [Embedded and WASI build commands and supported features](../portable/README.md)

## Native wire contract

Create a run with `POST /runs` and retain its `run_id` and `generation`. A run
has one sequence. A test that sends both channels to that same run consumes the
sequence in admission order. Separate runs isolate independent workers.

| Operation | Request or result |
| --- | --- |
| `POST /runs/{id}/email` | `{"generation":1,"message":{"to":"ada@example.test","subject":"Welcome","text":"Hello Ada"}}`. `text` or `html` is required. `to`, `cc`, `bcc` and `reply_to` take one address or a list of up to 50 |
| `POST /runs/{id}/sms` | `{"generation":1,"message":{"to":"+12025550123","text":"Hello Ada"}}`. `text` or a `media_urls` list is required |
| `GET /runs/{id}/messages` | `{"run_id":"run-730148226915","generation":1,"messages":[{"attempt":1,"status":202,"channel":"sms","message":{"to":"+12025550123","text":"Hello Ada"}}]}` |
| `GET /runs/{id}/receipts` | Server-side result for each recent attempt, including the injection stage and simulated acceptance where applicable |
| `POST /runs/{id}/reset` | Supply the current generation, then use the returned generation. Reset clears captures and receipts |
| `DELETE /runs/{id}` | Release the run and its diagnostic data |

The server captures the message when it admits the attempt, before the wait or
fault. A captured status is the configured status, or `409` for a send that an
[idempotency key check](#retry-a-resend-email-with-the-same-idempotency-key)
refused. Check the receipt for the server outcome, and check the worker for what it received. Capture is bounded to
the 32 most recent admissions. Generic attempts count toward that window. Invalid
envelopes, stale generations and rejected admissions consume no step. The native
server enforces its existing 8 KiB request limit. Runs and submitted content
expire together or disappear on restart. Keep the simulator on a trusted local
interface and use test data.

[Run limits and concurrency](recovery-runs.md) · [Fixtures and fault semantics](response-fixtures.md)
