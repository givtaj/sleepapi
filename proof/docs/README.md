<p align="center">
  <img src="docs/assets/sleepapi-rain-frog.png" width="192" alt="SleepAPI’s mascot, a sleepy orange desert rain frog">
</p>

# sleepapi

[![npm](https://img.shields.io/npm/v/%40sleepapi%2Fclient?label=npm%20%40sleepapi%2Fclient&logo=npm)](https://www.npmjs.com/package/@sleepapi/client)
[![crates.io](https://img.shields.io/crates/v/sleepapi?label=crates.io%20sleepapi&logo=rust)](https://crates.io/crates/sleepapi)
[![docs.rs](https://img.shields.io/docsrs/sleepapi?label=docs.rs&logo=docsdotrs)](https://docs.rs/sleepapi)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Website](https://sleepapi.givtaj.workers.dev/) · [Case study](https://givtaj.github.io/projects/sleepapi/)

**Test how your email or SMS worker handles provider retries and lost
acknowledgements, locally, before a real provider does it to you in production.**

Point your worker at SleepAPI instead of Resend or Twilio, script what the
"provider" replies, and check what your worker did about it:

- **Retries.** Reply `429` with `Retry-After`, then `202`, and check that the
  worker waited and sent once more, not five times.
- **Lost acknowledgements.** Accept the message, then drop the connection before
  the reply (`accept_then_drop`). The worker sees a network error, but the
  "provider" has the message. Does your worker resend it and double-send, or
  mark it for reconciliation?
- **Inspection.** Every submission is captured with its recipient, subject and
  text, and the receipt after a scripted drop records whether the simulated
  provider accepted it.

It works with the official Resend and Twilio Node SDKs by changing their base
URL, with the bundled JavaScript/TypeScript and Rust clients, or with plain
HTTP. Resend's Node SDK must be version 6.12.4 or newer. Older versions ignore the
`baseUrl` option and send to Resend itself. Use a made-up key in tests. Everything
runs on your machine with no provider account or hosted service.

| Package | Install | For |
| --- | --- | --- |
| [Docker image](https://github.com/givtaj/sleepapi/pkgs/container/sleepapi) | `docker run --rm -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi` | The local server |
| [`@sleepapi/client` on npm](https://www.npmjs.com/package/@sleepapi/client) | `npm install --save-dev @sleepapi/client` | Node.js and TypeScript tests against the server |
| [`sleepapi` on crates.io](https://crates.io/crates/sleepapi) | `cargo add --dev sleepapi` | Rust tests, in process, no server |

Writing Rust tests? The [`sleepapi` crate on crates.io](https://crates.io/crates/sleepapi) runs the
simulator inside your test process, with no server or Docker: `cargo add --dev sleepapi`.
See the [crate README](crates/sleepapi/README.md) and [API docs](https://docs.rs/sleepapi).

[Quickstart](#quickstart-a-lost-acknowledgement) ·
[Prompt for your coding agent](#next-run-it-against-your-own-worker) ·
[Resend and Twilio SDKs](examples/provider-sdks/README.md) ·
[npm client](https://www.npmjs.com/package/@sleepapi/client) ·
[Rust crate](https://crates.io/crates/sleepapi) ·
[Messaging guide](docs/messaging.md) · [API reference](#http-contract) ·
[Contributing](CONTRIBUTING.md)

## Quickstart: a lost acknowledgement

See it first in one command. All it needs is Docker in Linux-container mode:

```sh
docker run --rm ghcr.io/givtaj/sleepapi:0.1.1-alpha.11 demo
```

It starts a temporary server inside the container, sends one email whose reply
is lost, reads the attempt's receipt to learn that the provider accepted it, and
stops the server. It exits `0` only if every step behaves as shown:

```text
SleepAPI demo: a lost reply, recovered

1. Started a temporary SleepAPI server at http://127.0.0.1:61957.
2. Told it to accept the next email with 202, then drop the connection
   before replying (POST /runs).
3. Sent a welcome email to ada@example.test, as your worker would
   (POST /runs/{run_id}/email).
   No reply came: the connection closed before any response bytes.
   Resending now would deliver the email twice if the provider has it.
4. Read the attempt's receipt instead (GET /runs/{run_id}/receipts):
   outcome fault_injected, provider_accepted true.
5. The provider accepted the email, so your worker can mark it sent instead of
   resending. SleepAPI captured 1 email (GET /runs/{run_id}/messages).
6. Stopped the temporary server.

PASS: the reply was lost, the receipt showed the email was accepted, and it was sent once.
```

Without Docker, run `cargo run --locked -- demo` from a checkout with Rust 1.94
or newer. Releases 0.1.1-alpha.10 and earlier do not have the demo.

The steps below show the same lost reply by hand, after a rate limit, against
a server you start yourself. You need Docker in Linux-container mode, plus `curl` and
`jq` in a POSIX shell (macOS/Linux, WSL or Git Bash).

### 1. Start SleepAPI

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

Wait for `sleepapi listening` before continuing. The image runs on Linux AMD64
and ARM64 hosts. To build from source instead, see
[Build the current source](#build-the-current-source)
or run `cargo run --locked --bin sleepapi` from a checkout with Rust 1.94 or newer.

On a Mac, SleepAPI can start without an error on a port that another app already
uses, and then answers on `127.0.0.1` in that app's place. If your own app uses
port 3000, publish another port, as in `-p 127.0.0.1:3100:3000`, and use it in
`BASE_URL` below.

### 2. Script the provider: rate limit, then accept and drop the reply

In a second terminal, create a run. The first send gets `429` with
`Retry-After: 1`. The second is accepted with `202`, but the connection is
closed before your worker sees the reply. The run lives for one hour; without
`ttl_ms` it is five minutes.

```sh
BASE_URL=http://127.0.0.1:3000
RUN=$(curl -fsS "$BASE_URL/runs" \
  -H 'Content-Type: application/json' \
  -d '{"ttl_ms":3600000,"sequence":[
    {"status_code":429,"duration_ms":0,"fixture":{
      "content_type":"application/json",
      "body":"{\"error\":\"rate_limited\"}",
      "headers":{"retry-after":"1"}}},
    {"status_code":202,"duration_ms":0,"fault":{"type":"accept_then_drop"}}
  ]}')
RUN_ID=$(printf '%s' "$RUN" | jq -er '.run_id')
GENERATION=$(printf '%s' "$RUN" | jq -er '.generation')
```

### 3. Send the same email twice, as a worker would

```sh
send_welcome() {
  curl -sS -o /dev/null -w "HTTP %{http_code}\n" "$BASE_URL/runs/$RUN_ID/email" \
    -H 'Content-Type: application/json' \
    -d "{\"generation\":$GENERATION,\"message\":{
      \"to\":\"ada@example.test\",\"subject\":\"Welcome\",\"text\":\"Hello Ada\"}}"
}
send_welcome
sleep 1
send_welcome
```

Expected output:

```text
HTTP 429
curl: (52) Empty reply from server
HTTP 000
```

The second send looks like a network failure to the sender. A worker that blindly
retries it would deliver the welcome email twice.

### 4. See what the provider actually received

```sh
curl -fsS "$BASE_URL/runs/$RUN_ID/messages" \
  | jq -c '.messages[] | {attempt, status, to: .message.to}'
curl -fsS "$BASE_URL/runs/$RUN_ID/receipts" \
  | jq -c '.receipts[] | {attempt, outcome, provider_accepted}'
```

```text
{"attempt":1,"status":429,"to":"ada@example.test"}
{"attempt":2,"status":202,"to":"ada@example.test"}
{"attempt":1,"outcome":"completed","provider_accepted":null}
{"attempt":2,"outcome":"fault_injected","provider_accepted":true}
```

Both submissions were captured, and the receipt shows the second was accepted
even though the reply never arrived. In a real test, assert on these from your
test suite rather than reading them by eye. Clean up with
`curl -fsS -X DELETE "$BASE_URL/runs/$RUN_ID"` and `docker stop --timeout 7 sleepapi`
(or Ctrl-C for the Rust server).

### Next: run it against your own worker

Your coding agent can write the first test. Paste this prompt into it, in your own
project, on a machine with Docker.

```text
Write one test that shows what this project's email or SMS worker does after a rate limit
and after a lost reply. Use SleepAPI, a local stand-in for the provider's HTTP API:
https://github.com/givtaj/sleepapi
It does not speak SMTP. If the worker does, stop and tell me.

The test must not be able to reach the real provider, any other live service (such as
webhooks), or the project's real messages. In it, use made-up credentials and recipients,
and an empty database and queue that no other worker reads, even if the environment has
real ones. Stop before any send if the provider's base URL is not on 127.0.0.1. If the
worker uses an SDK, check in the SDK's installed code that it sends to that URL, and stop
if not: Resend's Node SDK ignores its baseUrl option before version 6.12.4. If the worker
runs only in a container, stop and tell me. Do not change how the worker behaves.

1. Find the code that sends one message, and what happens when a send fails. The test
   must be able to set the address of the provider and of any other live service, the
   database and the queue. If it cannot, make only that configurable and keep today's
   values as the default.
2. Start SleepAPI, and wait until http://127.0.0.1:3000/health answers {"status":"ok"}.
   If port 3000 is taken, use another host port, here and below.
   docker run --rm -d -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
   Without that answer, the test must be skipped, and the normal test output must show
   this command.
3. In the test, POST this JSON to http://127.0.0.1:3000/runs with
   Content-Type: application/json
   {"ttl_ms":3600000,"sequence":[
     {"status_code":429,"duration_ms":0,"fixture":{"body":"{}","headers":{"retry-after":"1"}}},
     {"status_code":200,"duration_ms":0,"fault":{"type":"accept_then_drop"}},
     {"status_code":200,"duration_ms":0,"fixture":{"body":"{\"id\":\"second-copy\"}"}}
   ]}
   Send 1 is rate-limited. Send 2 is accepted, but the connection closes before the reply.
   Shape the bodies as the provider returns them. The run lives for one hour, the maximum.
4. The answer has a run_id. Set the worker's base URL to
   http://127.0.0.1:3000/runs/RUN_ID/http/latest
   It takes any path, and every request takes the next step. If the worker falls back to
   a second provider, give that one the same base URL. If it makes other requests too,
   such as a login or a status lookup, give each its own step with a fitting reply (after
   send 2, a lookup finds the message). The list in step 6 does not show which request was
   which, so the test must note them in order, where the worker makes them. If one took a
   step meant for another kind, or if the list has one that the test did not note, the
   test fails with "steps do not fit" and never passes. Then fix the steps or the notes.
5. Let the worker process one small message (under 100 KB) as in production, with real
   timers and its own retries, including those of its queue or scheduler.
6. The worker is done when no further try is planned, also not by its queue or scheduler.
   A test that has to stop before then fails with "not finished" and never passes. When
   the worker is done, read http://127.0.0.1:3000/runs/RUN_ID/receipts. Its "receipts"
   list has one entry for each request that took a step. Then DELETE
   http://127.0.0.1:3000/runs/RUN_ID. Count the sends in the list:
   0: no send arrived. Fix the test.
   1: fail. The worker did not try again after the rate limit.
   2: pass. It tried again, and sent no second copy after the lost reply. If it stopped
      only because it had no tries left, tell me: it can still send a second copy.
   3: fail. It sent a second copy after the lost reply. Later requests are refused and not
      listed. A second copy is safe only if both carry the same idempotency key and the
      provider honors it. SleepAPI does not record that header, so check the code and the
      provider's docs. If it is safe, 3 passes too: tell me the test cannot check the key.
7. Run the test, stop the container if you started it, and tell me what the worker did and
   what it recorded for the message. Say from its code whether it waits as long as a
   Retry-After header asks, because the test does not check that. A failing test is a
   result: leave it failing, explain why, suggest the smallest fix, and change the worker
   only when I say so. The test says nothing about the real provider.
```

To set it up by hand instead:

- **Already using Resend or Twilio?** Set the official SDK's base URL to the run
  and keep your code unchanged: [Resend and Twilio SDK example](examples/provider-sdks/README.md).
- **Node.js or TypeScript worker:** the [`@sleepapi/client` package](https://www.npmjs.com/package/@sleepapi/client) and a
  [welcome-email retry test](docs/messaging.md#run-the-nodejs-and-react-examples).
- **Rust worker:** the [HTTP client and async worker example](docs/messaging.md#embed-the-library-in-a-rust-app).
- **Rust tests without a server:** the [`sleepapi` crate](https://crates.io/crates/sleepapi)
  scripts replies and captures sends in process. See its [README](crates/sleepapi/README.md).
- **The details:** [messaging wire contract](docs/messaging.md#native-wire-contract)
  and [fault semantics](docs/response-fixtures.md#transport-faults).

## Also included: generic retry sequences and delays

SleepAPI started as a general slow-and-failing HTTP endpoint, and those tools
still work for any HTTP client, not just messaging workers.

A recovery run replays a fixed sequence such as `503 → 503 → 200` on
`POST /runs/{run_id}/attempts`, and can be reset and replayed. To test an
existing client without changing how it builds requests, set its base URL to
`http://127.0.0.1:3000/runs/{run_id}/http/{generation}` (or `/http/latest` to
keep one URL across resets). Every request below it takes the next step,
whatever its method, path, query or body. See the
[recovery-run guide](docs/recovery-runs.md#point-an-unmodified-client-at-a-run) and the
[Python retry-client example](docs/client-acceptance.md).

Stateless routes wait for a configurable delay and return a chosen status, for
loading states and timeouts:

```sh
curl -sS http://127.0.0.1:3000/health

# Wait 400 ms without blocking a runtime worker.
curl -sS http://127.0.0.1:3000/sleep/tokio \
  -H 'Content-Type: application/json' \
  -d '{"duration_ms":400}'

# Simulate an email provider taking 1.2 seconds to reply.
curl -sS http://127.0.0.1:3000/simulate/email \
  -H 'Content-Type: application/json' \
  -d '{"duration_ms":1200,"method":"tokio_spawn"}'

# Simulate an SMS provider returning a delayed failure.
curl -i http://127.0.0.1:3000/simulate/sms \
  -H 'Content-Type: application/json' \
  -d '{"scenario":"delayed_failure","method":"thread_park"}'
```

For Windows PowerShell, these are the equivalents of the request examples.
They are provided for convenience and have not been executed on Windows in this release:

```powershell
Invoke-RestMethod -Uri http://127.0.0.1:3000/health
Invoke-RestMethod -Method Post -Uri http://127.0.0.1:3000/sleep/tokio -ContentType 'application/json' -Body '{"duration_ms":400}'
```

Example result (elapsed time varies):

```json
{
  "operation": "sleep",
  "simulated": true,
  "method": "tokio_sleep",
  "requested_duration_ms": 400,
  "elapsed_ms": 401.2,
  "status_code": 200,
  "blocks_thread": false
}
```

On these two stateless routes, email and SMS label the delay. To submit a
recipient and content, use the [run-scoped messaging API](docs/messaging.md).
The HTTP connection
stays open until the delay completes, including when selecting `tokio_spawn` or
a status such as `202`. This version has no background-job queue or polling API.

## Run with Docker

Each release from alpha.7 on publishes a prebuilt image at
`ghcr.io/givtaj/sleepapi` for Linux `amd64` and `arm64`. Use Docker Engine on
Linux or Docker Desktop in Linux-container mode on macOS and Windows; Rust is
not needed on the host. Docker runs the API locally; it does not connect to a
hosted SleepAPI service.

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

The container runs as a non-root user and listens on `0.0.0.0:3000` internally.
The command above exposes it only on your host's loopback address; to use
another host port, change the first number, as in `-p 127.0.0.1:3100:3000`.
Pin a version tag in tests and CI. `latest` follows the newest release.

### Configure and stop the container

Pass the [configuration](#configuration) variables with `-e`:

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 -e SLEEPAPI_CORS_ORIGINS=http://localhost:5173 -e SLEEPAPI_MAX_IN_FLIGHT=128 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

The image sets `SLEEPAPI_ADDR=0.0.0.0:3000` so that the published port works.
Leave it as it is and choose the host address and port with `-p`. The server
keeps runs in memory and writes no files, so no volume is needed and the
container also works with `--read-only`. A [runs file](#load-prepared-runs-at-startup)
is only read, so it can be mounted read-only too.

Stop it from another terminal with `docker stop --timeout 7 sleepapi`. The default
application grace period is five seconds; keep Docker's stop timeout longer than
`SLEEPAPI_SHUTDOWN_GRACE_MS` when overriding that setting. Docker forwards SIGTERM
to the binary running as PID 1.

With `--rm`, stopping the container also removes it, so the next `docker run`
can reuse the name and port. If `docker run` reports that the name `/sleepapi`
is already in use, or that port 3000 is already allocated, an earlier container
is still running: for example, its terminal was closed without stopping it, or
the Compose service below is up. Stop it with `docker stop --timeout 7 sleepapi`
(or `docker compose down`) and start again.

### Use with Docker Compose

The repository's [`compose.yaml`](compose.yaml) runs the same image, so
`docker compose up` in a checkout starts it on `http://127.0.0.1:3000`. Ctrl-C
stops the container but keeps it and the project network for the next
`docker compose up`; run `docker compose down` to remove both. To test
another service against SleepAPI, add it to your own Compose file. Other
services reach it by service name, at `http://sleepapi:3000`:

```yaml
services:
  sleepapi:
    image: ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
    ports:
      - "127.0.0.1:3000:3000"
    stop_grace_period: 7s

  worker:
    build: .
    environment:
      PROVIDER_BASE_URL: http://sleepapi:3000
    depends_on:
      - sleepapi
```

### Load prepared runs at startup

Runs you create with `POST /runs` are gone after a restart. For checks you
repeat often, list the runs in a JSON file and set `SLEEPAPI_RUNS_FILE` to its
path. SleepAPI creates them at startup with the IDs you choose, so other
services can use fixed URLs. Each entry is a `POST /runs` body plus a `run_id`:

```json
{
  "runs": [
    {
      "run_id": "payments-flaky",
      "sequence": [
        { "status_code": 503, "duration_ms": 200 },
        { "status_code": 503, "duration_ms": 200 },
        { "status_code": 200, "duration_ms": 50 }
      ]
    }
  ]
}
```

Runs files work from alpha.9 on. Mount the file read-only next to the service
that uses it:

```yaml
services:
  sleepapi:
    image: ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
    ports:
      - "127.0.0.1:3000:3000"
    environment:
      SLEEPAPI_RUNS_FILE: /etc/sleepapi/runs.json
    volumes:
      - ./sleepapi-runs.json:/etc/sleepapi/runs.json:ro
    read_only: true
    stop_grace_period: 7s

  worker:
    build: .
    environment:
      PAYMENTS_BASE_URL: http://sleepapi:3000/runs/payments-flaky/http/latest
    depends_on:
      sleepapi:
        condition: service_healthy
```

Runs from the file do not expire unless an entry sets `ttl_ms`. A mistake in the
file stops SleepAPI at startup with a message that names the entry, for example
`sleepapi: invalid SLEEPAPI_RUNS_FILE /etc/sleepapi/runs.json: runs[0] "payments-flaky": sequence[1]: duration_ms must be in 0..=30000`.
The file must exist on the host before `docker compose up` and be readable by
all users (`chmod 644`), because the image runs as user 65532.

Between checks, reset a run to start its sequence again, or run
`docker compose restart sleepapi` to recreate every run from the file. URLs with
`latest` as the generation keep working after a reset. The
[recovery-run guide](docs/recovery-runs.md#load-runs-from-a-file-at-startup) has
the full file format and reset commands, and
[examples/prepared-runs](examples/prepared-runs/compose.yaml) is a runnable
Compose example.

### Use in GitHub Actions

Run it as a service container next to the job's steps:

```yaml
jobs:
  test:
    runs-on: ubuntu-latest
    services:
      sleepapi:
        image: ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
        ports:
          - 3000:3000
    steps:
      - uses: actions/checkout@v6
      - run: curl -fsS --retry 10 --retry-delay 1 --retry-all-errors http://127.0.0.1:3000/health
      - run: npm test
```

### Wait until it is ready

The server is ready when `GET /health` returns `200`, usually well under a
second after the container starts. From alpha.8 on, the image includes a
Docker health check that runs `sleepapi healthcheck` inside the container, so
`docker ps` shows `healthy`, a GitHub Actions service
container is ready before the first step runs, and Compose can order startup:

```yaml
    depends_on:
      sleepapi:
        condition: service_healthy
```

The probe is a short-lived process that Docker starts in the container every
ten seconds. To leave it out of a timing-sensitive run, start the container
with `docker run --no-healthcheck`.

### Build the current source

To run unreleased changes, build the image yourself:

```sh
git clone https://github.com/givtaj/sleepapi.git
cd sleepapi
docker build -t sleepapi:dev .
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 sleepapi:dev
```

The same Dockerfile serves both Intel/AMD and ARM64 hosts. The `dev` tag describes your
local checkout, which may differ from a released version. Building requires
network access to download base images and Rust dependencies. The Rust compiler
stays in the build stage, outside the runtime image.

## Run with Rust

Install Rust 1.94 or newer, then from this directory:

```sh
cargo run --locked
```

The server listens at `http://127.0.0.1:3000` by default.


## Scenarios

Choose a scenario independently of how the server waits. All seven presets work
on all four named routes, and on `/sleep`, `/simulate/email`, and `/simulate/sms`.
`GET /scenarios` lists the presets and their defaults.

| `scenario` | Default delay | HTTP status | Client behavior to exercise |
| --- | --- | --- | --- |
| `fast_success` | 50 ms | 200 | Normal successful response |
| `slow_provider` | 2000 ms | 200 | Loading state during a slow dependency |
| `delayed_failure` | 800 ms | 503 | Temporary failure and retry/backoff handling |
| `client_timeout` | 3000 ms | 200 | Client abandons the request before a response arrives |
| `rate_limited` | 100 ms | 429 | Client respects the retry delay |
| `invalid_request` | 50 ms | 400 | Client displays an error and fixes input |
| `upstream_timeout` | 2000 ms | 504 | Client receives a gateway timeout response |

```sh
curl -i http://127.0.0.1:3000/sleep/tokio-spawn \
  -H 'Content-Type: application/json' \
  -d '{"scenario":"delayed_failure"}'

# Use the same scenario with a different waiting mechanism and shorter delay.
curl -i http://127.0.0.1:3000/sleep/thread \
  -H 'Content-Type: application/json' \
  -d '{"scenario":"rate_limited","duration_ms":50}'

# Expected: curl times out with exit code 28, before the server answers 200.
curl --max-time 0.5 http://127.0.0.1:3000/sleep/park \
  -H 'Content-Type: application/json' \
  -d '{"scenario":"client_timeout"}'
```

`duration_ms` overrides a preset's delay, including `0`. A preset fixes the
status: sending both `scenario` and `status_code` returns `422`. Omit `scenario`
to choose an arbitrary supported `status_code`. Configured duration and capacity
limits apply to presets too. `scenario`, `duration_ms`, and `status_code` may be
omitted or set to `null`; a provided `method` must be a valid method name.

`client_timeout` does not manufacture a server error: your client's deadline
causes the timeout. `upstream_timeout` produces an actual HTTP `504` response.
Presets are stateless, so repeated failure requests keep failing. For a finite
"fail twice, then succeed" sequence, use the separate
[recovery run API](docs/recovery-runs.md). Clients still initiate
each attempt; the server does not retry requests automatically.

Concurrent bursts, overload, and cancellation are client-driven experiments:
send parallel requests to a named route, lower `SLEEPAPI_MAX_IN_FLIGHT` to reach
capacity, or cancel a pending request. The tests check concurrent timers, health
responsiveness on a single runtime thread, cancellation cleanup, continued
started blocking work, and parking through early wake-ups. The thread and park
routes really occupy blocking-pool threads; these are not aliases for a Tokio timer.

## Failure responses

Every simulated `4xx` or `5xx` response includes timing metadata and a structured
`error` with a stable `code`, readable `message`, and `retryable` hint. For example,
`delayed_failure` returns HTTP `503`, `Retry-After: 1`, and a body like this:

```json
{
  "operation": "sleep",
  "simulated": true,
  "method": "tokio_spawn",
  "scenario": "delayed_failure",
  "requested_duration_ms": 800,
  "elapsed_ms": 801.2,
  "status_code": 503,
  "blocks_thread": false,
  "error": {
    "code": "service_unavailable",
    "message": "Simulated provider is temporarily unavailable. Retry later.",
    "retryable": true
  }
}
```

The failure presets use `invalid_request` (400, not retryable), `rate_limited`
(429, retryable), `service_unavailable` (503, retryable), and `upstream_timeout`
(504, retryable). Custom `408`, `500`, and `502` responses are also marked
retryable; other custom error statuses are not. Clients decide whether and how
to retry. For `429` and `503`, `Retry-After: 1` suggests waiting one second; this
does not promise the next attempt succeeds. See the HTTP specifications for
[429](https://www.rfc-editor.org/rfc/rfc6585.html#section-4) and
[Retry-After](https://www.rfc-editor.org/rfc/rfc9110.html#name-retry-after).

Custom `401` responses include a representative `WWW-Authenticate: Bearer
realm="sleepapi"` challenge. Custom `405` responses include `Allow: GET`, modeling
a provider that expects GET. These are mock provider responses; the simulation
request is still POST, and no credentials are checked. Actual routing errors
report the real allowed methods (for example, `Allow: POST` on a sleep route).

This API does not model range responses, delta encoding, proxy authentication,
or protocol upgrades. Status codes `206`, `226`, `407`, `416`, and `426` are
rejected with `422`, as are bodyless statuses `204`, `205`, and `304`. Other custom
statuses simulate the status and JSON result, not a complete provider protocol;
for example, a `302` response does not configure a redirect destination.

Validation, routing, and capacity rejections skip the configured simulation delay
and use `simulated: false`; body parsing can still take time. An internal waiting-task
failure also uses `simulated: false`, but may occur after waiting has started. For example,
exhausting the shared capacity returns HTTP `429`, `Retry-After: 1`, and:

```json
{
  "simulated": false,
  "status_code": 429,
  "error": {
    "code": "capacity_exceeded",
    "message": "All simulation slots are busy; retry later.",
    "retryable": true
  }
}
```

## HTTP contract

| Endpoint | Behavior |
| --- | --- |
| `GET /health` | Immediate health response, independent of simulation capacity |
| `GET /metadata` | Capabilities and configured limits; [available since alpha.5](docs/server-metadata.md) |
| `GET /methods` | Methods, defaults, and configured limits |
| `GET /scenarios` | Available presets, descriptions, default delays and statuses |
| `POST /sleep/tokio` | Wait with a Tokio timer in the request task |
| `POST /sleep/tokio-spawn` | Wait with a Tokio timer in a separate task, then join it |
| `POST /sleep/thread` | Sleep a thread in the blocking pool |
| `POST /sleep/park` | Park a thread in the blocking pool |
| `POST /sleep` | Select a waiting method in the JSON body |
| `POST /simulate/email` | Same wait, labeled as a simulated email operation |
| `POST /simulate/sms` | Same wait, labeled as a simulated SMS operation |
| `GET /runs`, `POST /runs` | Inspect recovery limits or create an isolated run |
| `GET /runs/{run_id}` | Inspect the run's sequence, generation, budget and expiry |
| `POST /runs/{run_id}/attempts` | Consume the next sequence step using the current generation |
| any method on `/runs/{run_id}/http/{generation}` and paths below it | Base URL for an unmodified client: each request takes the next step; `generation` is a number or `latest` (since alpha.7) |
| `POST /runs/{run_id}/email`, `POST /runs/{run_id}/sms` | Capture one message and execute the next configured response (since alpha.7) |
| `POST /runs/{run_id}/providers/{generation}/resend/emails` | Resend-shaped send for the official SDK; captured like an email (since alpha.7). `generation` can also be `latest` since alpha.9 |
| `POST /runs/{run_id}/providers/{generation}/twilio/2010-04-01/Accounts/{account}/Messages.json` | Twilio-shaped send for the official SDK; captured like an SMS (since alpha.7). `generation` can also be `latest` since alpha.9 |
| `GET /runs/{run_id}/messages` | Inspect messages among the 32 most recent admissions |
| `GET /runs/{run_id}/receipts` | Inspect the newest bounded attempt receipts |
| `POST /runs/{run_id}/reset` | Advance generation, restart the sequence and clear receipts |
| `DELETE /runs/{run_id}` | Remove a run and its retained state |

The read-only [metadata endpoint and capability-check example](docs/server-metadata.md)
is available since alpha.5; the older alpha.4 source does not contain `/metadata`.
Check explicit capabilities rather than inferring support from the package
version; metadata is a declaration, not verified binary or image provenance.

The stateless sleep and simulation POST endpoints accept a JSON object with
`scenario`, `duration_ms`, and `status_code`. Send `{}` to use the
defaults. The four named `/sleep/...` endpoints fix the waiting method in the
route and reject a `method` field in the body, even if it matches the route.

The generic `/sleep`, `/simulate/email`, and `/simulate/sms` endpoints remain
available and also accept `method` to choose how to wait.
The `/runs` endpoints have their own [request contract](docs/recovery-runs.md);
attempts and resets require a `generation` field.

| Field | Default | Accepted values |
| --- | --- | --- |
| `duration_ms` | `400` | Integer from `0` through the configured maximum |
| `method` | `"tokio_sleep"` | One of the four names above; generic endpoints only |
| `status_code` | `200` | Integer `200`–`599`, except `204`, `205`, `206`, `226`, `304`, `407`, `416`, and `426` |
| `scenario` | None | One of the seven preset names above; selects default delay and status |

Bodyless and unsupported protocol-specific statuses are excluded as described above. The requested
status is the actual HTTP response status, including simulated errors. Unknown
fields are rejected to catch configuration typos. Bodies are limited to 8 KiB.

Malformed JSON returns `400`; invalid fields, excessive duration, or disallowed
status codes return `422`; missing JSON content type returns `415`; oversized
bodies return `413`; unknown operations return `404`. These errors have the shape
shown for actual API rejections above. Unsupported HTTP methods return `405` in
the same format. Valid requests finding all simulation slots occupied at admission
get `429` without waiting for a slot. Simulated failures have
the normal result shape with `simulated: true` plus the structured `error` object.

`elapsed_ms` measures server time from admission to wait completion, including
task scheduling and blocking-pool queue time. It excludes body parsing, response
serialization, and network travel. Delays are approximate and can overshoot due
to scheduling and timer resolution; this is not a precise benchmarking clock.

## Browser clients

Allow your frontend's exact origin to enable cross-origin JSON requests:

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 -e SLEEPAPI_CORS_ORIGINS=http://localhost:5173 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

From a source checkout, the equivalent is
`SLEEPAPI_CORS_ORIGINS=http://localhost:5173 cargo run --locked`.

From that frontend:

```js
const response = await fetch("http://127.0.0.1:3000/sleep/tokio", {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({ scenario: "rate_limited" }),
});
console.log(response.status, response.headers.get("Retry-After"));
console.log(await response.json());
```

Use a comma-separated list for multiple origins, such as
`http://localhost:5173,http://127.0.0.1:5173`. Origins contain a scheme, host, and
optional port, with no trailing slash or path. Wildcards and credential-bearing
URLs are rejected. An unset or empty list leaves cross-origin access disabled.
This permits GET, HEAD, POST, and DELETE with `Content-Type` and `Authorization` headers,
and exposes `Retry-After`, `WWW-Authenticate`, `Allow`, and the fixture's
`X-Request-ID` header to JavaScript. Cookie
credentials are not enabled. CORS controls browser access; it is not authentication.

## Configuration

| Environment variable | Default | Meaning |
| --- | --- | --- |
| `SLEEPAPI_ADDR` | `127.0.0.1:3000`; `0.0.0.0:3000` in the Docker image | Listen IP and port (IPv6 uses `[::1]:3000`) |
| `SLEEPAPI_MAX_DURATION_MS` | `30000` | Maximum requested wait; `1`–`3600000` |
| `SLEEPAPI_MAX_IN_FLIGHT` | `64` | Shared active-wait limit; `1`–`1024` |
| `SLEEPAPI_SHUTDOWN_GRACE_MS` | `5000` | Time to drain after first Ctrl-C/SIGTERM; `1`–`60000` |
| `SLEEPAPI_CORS_ORIGINS` | Empty | Comma-separated exact frontend origins; empty disables CORS |
| `SLEEPAPI_RUNS_FILE` | Unset | JSON file of runs to create at startup; see [Load prepared runs at startup](#load-prepared-runs-at-startup) (since alpha.9) |
| `RUST_LOG` | `sleepapi=info` | Tracing filter |

With Docker, pass each variable with `-e` and choose the host port with `-p`:

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3100:3000 -e SLEEPAPI_MAX_DURATION_MS=60000 -e SLEEPAPI_MAX_IN_FLIGHT=128 ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

From a source checkout:

```sh
SLEEPAPI_ADDR=127.0.0.1:3100 \
SLEEPAPI_MAX_DURATION_MS=60000 \
SLEEPAPI_MAX_IN_FLIGHT=128 \
cargo run --locked
```

If the configured maximum is below the default 400 ms, provide `duration_ms`
explicitly. Invalid configuration stops startup with exit status 1 and a
one-line `sleepapi: ...` message on standard error. The server defaults to
loopback; it is a local development tool with no authentication.

`sleepapi healthcheck` requests `/health` from the server at `SLEEPAPI_ADDR`
and exits `0` only when it answers `200`. The image's Docker health check uses it.

`sleepapi --version` (or `-V`) prints the name and package version and exits.
Releases 0.1.1-alpha.10 and earlier do not have it.

Stateless simulation requests and recovery-run attempts share the same capacity
pool. Run creation, inspection, reset, and deletion do not consume simulation
slots. The limit counts waiting work,
including blocking work that outlives its request future. It does not cap all TCP
connections or all HTTP requests. Tokio's blocking pool has its own thread limit;
work can queue there if your configured admission limit is larger.

When a request future is dropped, direct async sleeps are dropped and spawned
async sleeps are aborted. A client disconnect does not guarantee immediate
request-future cancellation. Already-started blocking work runs to completion
and keeps its capacity slot until it finishes during normal operation.

Ctrl-C or SIGTERM stops accepting connections and starts the configured shutdown
grace period. The server exits with code `0` when requests and started blocking
work finish and the best-effort log flush returns. A second signal or the grace
deadline forces process exit with code `2`, including when a client never
finishes its request body, blocking work is still running, or log output is
stuck. Choose a longer grace period if your test needs pending requests
to complete. The deadline terminates the process; it does not make OS-thread
sleep or parking individually cancellable.
See [Tokio's blocking-task lifecycle](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html).

Logs are written to stdout by a dedicated worker through a bounded queue of
1024 records. When the queue fills, new records are dropped so slow or stopped
log readers cannot block HTTP requests. Logging teardown shares the original
shutdown grace period; forced exits do not wait for log output. Queued records
and final shutdown messages are best effort and may be lost.

## Waiting methods

| Endpoint | `method` | What waits | Implementation |
| --- | --- | --- | --- |
| `POST /sleep/tokio` | `tokio_sleep` (default) | The request's async task | Await `tokio::time::sleep` directly |
| `POST /sleep/tokio-spawn` | `tokio_spawn` | A separate async task; the handler awaits its result | `tokio::spawn` + timer + await the join handle |
| `POST /sleep/thread` | `thread_sleep` | An OS thread in Tokio's blocking pool | `spawn_blocking` + `std::thread::sleep` |
| `POST /sleep/park` | `thread_park` | An OS thread in Tokio's blocking pool | `spawn_blocking` + repeated `std::thread::park_timeout` |

An async task is not an OS thread. A Tokio timer suspends the task while runtime
workers can do other work. Thread sleeping and parking occupy a blocking-pool
thread for the duration; they do not run on the async worker threads.
`/sleep/tokio` awaits the timer inside the request task. `/sleep/tokio-spawn`
creates a separate Tokio task to await the timer, then the request task awaits
that task's join handle. Both keep the HTTP request open until the timer finishes;
spawning adds task scheduling and joining without making the timer faster.

The original inspiration was a thread that sleeps, stores a result, then calls
`waker.wake()`. Here, Tokio's timer or join handle provides that wake-up mechanism.
There is no hand-written `Future` or manual waker in this first version.

Parking differs from sleeping because it can be interrupted by an unpark token
or a spurious wake. The parking implementation checks elapsed time and parks
again until the requested duration is complete. This is a timed parking experiment;
there is no HTTP unpark endpoint. See the [Rust parking documentation](https://doc.rust-lang.org/std/thread/fn.park_timeout.html).

## Develop

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 -B -m unittest discover -s scripts -p 'test_*.py' -v
cargo build --release --locked
python3 scripts/alpha-smoke.py --binary target/release/sleepapi
python3 examples/retry-client.py --binary target/release/sleepapi
```

Run the container checks locally with Docker and Python 3:

```sh
docker build -t sleepapi:ci .
python3 scripts/docker-smoke.py sleepapi:ci --metadata --healthcheck
```

See [CONTRIBUTING](CONTRIBUTING.md#what-the-checks-cover) for what each check
covers and what CI runs, and [Releasing](docs/RELEASING.md) for the
source-release checklist.

The code is split into the HTTP contract (`src/lib.rs`), the four waiting
implementations (`src/wait.rs`), environment configuration (`src/config.rs`),
scenario presets (`src/scenario.rs`), error responses (`src/error.rs`),
and server startup/shutdown (`src/main.rs`).

## Project status

The latest release is
[v0.1.1-alpha.11](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.11),
published as `ghcr.io/givtaj/sleepapi` and `@sleepapi/client` as well as source.
It adds `sleepapi demo`, `sleepapi --version`, `checkRun()` in `@sleepapi/client`
and random run IDs. Three changes can break an existing script or test; see the
[changelog](CHANGELOG.md).
Alpha.10 let a separate worker join a test's messaging run and added `--summary`
to the retry-client example, alpha.9 added runs loaded from a file at startup and
`latest` on the provider routes, alpha.8 the image health check, and alpha.7 was
the first release with the email/SMS routes and the Resend and Twilio adapters
used in the quickstart.
Release dates are in the changelog. Each release's verified commit and CI run
are in its [release notes](https://github.com/givtaj/sleepapi/releases).

Current focus is the notification-worker use case above. These parts are frozen:
they keep working and stay tested, but get no new features for now.

- The embedded WebAssembly build, the WASI HTTP component and the browser
  playground ([portable engine](portable/README.md)).
- Resource benchmarks and the benchmark tooling.

## License

MIT; see [LICENSE](LICENSE).
