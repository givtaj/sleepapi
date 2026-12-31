# @sleepapi/client

[npm](https://www.npmjs.com/package/@sleepapi/client) ·
[source](https://github.com/givtaj/sleepapi/tree/main/packages/client) ·
[Rust crate](https://crates.io/crates/sleepapi)

JavaScript and TypeScript client for [SleepAPI](https://github.com/givtaj/sleepapi),
a local server that simulates slow, failing and lost HTTP responses so you can
test retries, timeouts and email/SMS senders.

Start the server in a terminal of its own:

```sh
docker run --rm -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi
```

Install the client in your project:

```sh
npm install --save-dev @sleepapi/client
```

```js
import { connect } from "@sleepapi/client";

const sleepapi = connect("http://127.0.0.1:3000");
```

See the [messaging guide](https://github.com/givtaj/sleepapi/blob/main/docs/messaging.md)
for runs, captured messages and worker retry examples. The client uses the
global `fetch` and has no dependencies. MIT licensed.
