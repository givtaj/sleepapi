# Test a Resend or Twilio send with SleepAPI

This example runs the official Node clients against a local SleepAPI server. Resend posts JSON and Twilio posts form data. The test scripts a failure and success for each channel, submits the messages, and checks the four payloads SleepAPI captured.

Start the server from the repository root.

```sh
cargo run --locked --bin sleepapi
```

In another terminal, install the pinned clients and run the test.

```sh
cd examples/provider-sdks
npm ci
npm test
```

The default server URL is `http://127.0.0.1:3000`. Set `SLEEPAPI_BASE_URL` to select another loopback port, including a locally published Docker port. The example uses explicit synthetic credentials.

Inside `withRun`, use the URL for the SDK you already call.

```js
const resend = new Resend("re_synthetic", { baseUrl: run.providerBaseUrl("resend") })
const messaging = twilio(accountSid, "synthetic-token", { region: "", edge: "" })
messaging.api.baseUrl = run.providerBaseUrl("twilio")
```

For Resend, supply `from`, one `to` address, `subject`, and `text`. For Twilio, supply `from`, `to`, and `body`. Each adapter checks the sender and captures the recipient and text, plus the subject for email. Set each step’s JSON `body` to the fields your SDK reads, such as a Resend `id` or Twilio `sid` and `status`. A step without a fixture returns the standard SleepAPI simulation response.
