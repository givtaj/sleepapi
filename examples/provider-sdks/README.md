# Test a Resend, Twilio or AWS send with SleepAPI

This example runs the official Node clients against a local SleepAPI server. Resend posts JSON and Twilio posts form data. The test scripts a failure and success for each channel, submits the messages, and checks the four payloads SleepAPI captured. In releases after alpha.11, it also loses the reply to an email, sends it again with the same `idempotencyKey`, and checks that Resend's client gets the first `id` back.

A second file, `aws.mjs`, does the same with the AWS SDK for JavaScript: SES for email and SNS for SMS. It also needs a server newer than alpha.11, and says that it was skipped on an older one. It shows what the SDK does by itself after a lost reply, a rate limit, an outage and a late reply. See [Send with the AWS SDK](../../docs/messaging.md#send-with-the-aws-sdk).

Start the server with Docker.

```sh
docker run --rm --name sleepapi \
  -p 127.0.0.1:3000:3000 \
  ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

Wait for `sleepapi listening`. To run from source instead, use `cargo run --locked --bin sleepapi` from the repository root.

In another terminal, install the pinned clients and run the test.

```sh
cd examples/provider-sdks
npm ci
npm test
```

The default server URL is `http://127.0.0.1:3000`. Set `SLEEPAPI_BASE_URL` to select another loopback port, including a locally published Docker port. The example uses explicit synthetic credentials.

Inside `withRun`, use the URL for the SDK you already call. Resend's Node SDK must be version 6.12.4 or newer. Older versions ignore the `baseUrl` option and send to Resend itself. Use a made-up key in tests.

```js
const resend = new Resend("re_synthetic", { baseUrl: run.providerBaseUrl("resend") })
const messaging = twilio(accountSid, "synthetic-token", { region: "", edge: "" })
messaging.api.baseUrl = run.providerBaseUrl("twilio")
```

Send the same payload your application sends. For Resend, `from`, `to`, `subject`, and `text` or `html` are required; SleepAPI captures the sender, recipients (`to`, `cc`, `bcc`, `reply_to`), subject, text and HTML. Headers, attachments, tags and other Resend fields are accepted but not captured. For Twilio, `To`, a sender (`From` or `MessagingServiceSid`), and `Body`, `MediaUrl` or `ContentSid` are required; SleepAPI captures the sender (`from` or `messaging_service_sid`), recipient, body, media URLs and `content_sid`, and ignores other parameters such as `StatusCallback`. Provider requests can be up to 256 KiB. Set each step’s JSON `body` to the fields your SDK reads, such as a Resend `id` or Twilio `sid` and `status`. On these two routes, a step without a fixture returns the standard SleepAPI simulation response.
