# sleepapi

[crates.io](https://crates.io/crates/sleepapi) · [API docs](https://docs.rs/sleepapi) ·
[source](https://github.com/givtaj/sleepapi/tree/main/crates/sleepapi) ·
[npm client](https://www.npmjs.com/package/@sleepapi/client)

Simulate outbound email, SMS and HTTP requests in Rust tests. Script how the
provider replies (success, 429 with `Retry-After`, 500, a slow reply, a lost
reply), then assert on exactly what your code sent.

The types are provider-neutral: one `Email`, one `Sms` and one generic HTTP
`Request`, so the same simulator stands in for SES, Twilio, Bandwidth, Slack
and any other async call to the outside. Provider-specific types can come later.

```sh
cargo add --dev sleepapi
```

Or add it by hand:

```toml
[dev-dependencies]
sleepapi = "0.1"
```

## Script replies and check what was sent

```rust
use sleepapi::{Email, Error, Reply, Sim, Sms};
use std::time::Duration;

#[tokio::test]
async fn welcome_email_retries_once() {
    let sim = Sim::new();
    sim.email()
        .reply(Reply::status(429).retry_after(1))
        .reply(Reply::status(202).json(serde_json::json!({ "id": "msg_1" })));

    // Your code calls sim.email().send(...) through whatever it injects.
    my_app::send_welcome(&sim, "ada@example.test").await.unwrap();

    let sent = sim.email().sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].to, ["ada@example.test"]);
}
```

| Reply | What the caller sees |
| --- | --- |
| `Reply::ok()`, `Reply::status(202)` | that status |
| `.json(value)`, `.body("...")`, `.header(k, v)` | that body and header |
| `.retry_after(secs)` | `retry-after` header, read back with `response.retry_after()` |
| `.delay(Duration)` / `.delay_ms(ms)` | waits first (works with `tokio::time::pause`) |
| `Reply::lost()` | message is captured, caller gets `Err(Error::ReplyLost)` |

Replies are used in order, one per send. Sends after the script runs out get
`200 OK`. Each channel (`email()`, `sms()`, `request()`) has its own script and
its own captured list: `sent()`, `last()`, `remaining()`.

## Plug it into your app

Keep the provider behind a small trait in your app, and give tests an
implementation backed by the simulator:

```rust
#[async_trait::async_trait] // or native async fn in traits
trait Mailer: Send + Sync {
    async fn send(&self, email: sleepapi::Email) -> anyhow::Result<()>;
}

struct SimMailer(sleepapi::Sim);

#[async_trait::async_trait]
impl Mailer for SimMailer {
    async fn send(&self, email: sleepapi::Email) -> anyhow::Result<()> {
        let reply = self.0.email().send(email).await?;
        anyhow::ensure!(reply.is_success(), "provider returned {}", reply.status);
        Ok(())
    }
}
```

Your SES, Twilio or Bandwidth implementation maps the same `Email` or `Sms`
into the provider SDK call.

## Code that makes real HTTP calls

For a Slack webhook or any other request your code sends with `reqwest` (or a
provider SDK with a configurable endpoint), start the local server and point the
URL at it. Requests land in `sim.request()` and are answered from its script.
`Reply::lost()` closes the connection without a reply.

```rust
let sim = sleepapi::Sim::new();
sim.request().reply(sleepapi::Reply::status(500));
let server = sim.serve().await?; // 127.0.0.1 on a free port, stops on drop

let webhook = format!("{}/services/T000/B000", server.url());
notify_slack(&webhook, "deployed").await;

let sent = sim.request().last().unwrap();
assert_eq!(sent.url, "/services/T000/B000");
assert_eq!(sent.body_json().unwrap()["text"], "deployed");
```

To play an outage, drop `server`: its open connections close too, and nobody
gets a reply any more. A header that your code sent twice has both values, joined
with `, `. For a body that is not text, such as an image, `sent.body_bytes()` has
the exact bytes.

Version 0.1.0 still answers a client that is already connected, keeps only the
last value of such a header, leaves out header values that are not ASCII, and has
no `body_bytes()`.

The server is behind the default `server` feature. Use
`default-features = false` if you only need the in-process API.

## Releasing

Bump `version` in `Cargo.toml`, merge, then push a matching tag such as
`git tag sleepapi-v0.1.0 && git push origin sleepapi-v0.1.0`. The `Rust crate`
workflow tests and publishes it with the `CARGO_REGISTRY_TOKEN` secret.

## License

MIT
