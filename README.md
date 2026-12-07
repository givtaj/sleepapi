<p align="center">
  <img src="docs/assets/sleepapi-rain-frog.png" width="192" alt="SleepAPI’s mascot, a sleepy orange desert rain frog">
</p>

# sleepapi

Test how your HTTP client handles slow responses, failures, and recovery with
repeatable local scenarios. SleepAPI lets you:

- Exercise loading states and timeouts with configurable response delays.
- Test retries against a sequence such as `503 → 503 → 200`, then reset and replay it.
- Return exact response bodies or simulate dropped connections and truncated responses.

SleepAPI is built with Rust, Axum, and Tokio. It runs locally with no external
provider or hosted service. SleepAPI ships **source plus a Dockerfile**; build
the image locally using Docker's configured default platform. The quickstart
uses the published **v0.1.1-alpha.6** source. See the
[release notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.6).

Testing a notification worker? Current source includes a JavaScript/TypeScript SDK,
a Rust HTTP client, and a Rust library you can embed directly. Run an email
through a `429 → 202` retry, inspect both submissions, or simulate a provider
accepting the email and dropping the reply. [Run the Node.js and React examples](docs/messaging.md#run-the-nodejs-and-react-examples) · [Messaging guide](docs/messaging.md)

[First request](#make-your-first-request) · [Choose a client test](docs/README.md) ·
[Retry quickstart](#quickstart-two-failures-then-success) · [API reference](#http-contract) ·
[Configuration](#configuration) · [Development](#develop) · [Contributing](CONTRIBUTING.md)

## Make your first request

From this source directory, start SleepAPI with Rust 1.94 or newer:

```sh
cargo run --locked
```

For Docker, follow [Start SleepAPI](#1-start-sleepapi). Wait for
`sleepapi listening`, then send one request from a second terminal:

```sh
curl -sS -i http://127.0.0.1:3000/sleep/tokio \
  -H 'Content-Type: application/json' \
  -d '{"scenario":"rate_limited"}'
```

Expect HTTP `429`, a `Retry-After: 1` header and the error code
`rate_limited`. This preset returns the same response each time.

### Watch a client retry

With the server running, use Python 3.9 or newer to run the example from
this checkout:

```sh
python3 examples/retry-client.py --base-url http://127.0.0.1:3000 --summary
```

The example shows the client's `503 → 503 → 200` recovery and how it handles
a dropped connection and a truncated response. It repeats both runs after
reset and ends with `PASS  Verified 12 server receipts and deleted 2 runs.`
With the script from the alpha.6 archive, omit `--summary` and look for
`"passed": true` in the JSON report.

[Choose another client test](docs/README.md), or stop the native server with
Ctrl-C. For Docker, use `docker stop --timeout 7 sleepapi`.

## Quickstart: two failures, then success

In this quickstart the client sends `POST /runs/{run_id}/attempts` with the run's current
generation in a JSON object, such as `{"generation":1}`. To exercise an existing
client's retry policy, its request builder must be able to send that method,
path, and body. The [Python retry-client example](docs/client-acceptance.md)
compares the responses the client received with the server's receipts.

This example creates a run, sends three requests, then resets and replays the
sequence. Use a POSIX shell (macOS/Linux, WSL, or Git Bash) with Git, `curl`,
and `jq` installed, and Docker running in Linux-container mode. Docker compiles
the Rust server during the build.

### 1. Start SleepAPI

In one terminal, clone the released source, build its Dockerfile, and start the
server. The build uses your Docker platform defaults; no `--platform` override
is required:

```sh
git clone --branch v0.1.1-alpha.6 --depth 1 https://github.com/givtaj/sleepapi.git sleepapi-alpha6
cd sleepapi-alpha6
docker build -t sleepapi:0.1.1-alpha.6 .
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 sleepapi:0.1.1-alpha.6
```

The first build downloads base images and Rust dependencies. Wait for
`sleepapi listening` before continuing. You can also [build the current source](#build-the-current-source)
or [run with Rust](#run-with-rust).

### 2. Get two failures followed by success

Run the remaining steps in a second terminal, keeping the same shell open so
the variables and function remain available. Create a run and save its returned
ID and generation:

```sh
BASE_URL=http://127.0.0.1:3000
RUN=$(curl -fsS "$BASE_URL/runs" \
  -H 'Content-Type: application/json' \
  -d '{"sequence":[
    {"status_code":503,"duration_ms":50},
    {"status_code":503,"duration_ms":50},
    {"status_code":200,"duration_ms":50}
  ]}')
RUN_ID=$(printf '%s' "$RUN" | jq -er '.run_id')
GENERATION=$(printf '%s' "$RUN" | jq -er '.generation')

try_sequence() {
  for attempt in 1 2 3; do
    curl -sS -o /dev/null -w "Attempt $attempt: HTTP %{http_code}\n" \
      "$BASE_URL/runs/$RUN_ID/attempts" \
      -H 'Content-Type: application/json' \
      -d "{\"generation\":$GENERATION}"
  done
}
try_sequence
```

Expected output:

```text
Attempt 1: HTTP 503
Attempt 2: HTTP 503
Attempt 3: HTTP 200
```

These are actual HTTP statuses. The loop sends each request; SleepAPI does not
retry for you. The attempt requests deliberately omit curl's `--fail` flag
because the `503` responses are expected.

### 3. Reset and repeat

Reset the run, save the **new generation** from the response, and call the same
function again:

```sh
RESET=$(curl -fsS "$BASE_URL/runs/$RUN_ID/reset" \
  -H 'Content-Type: application/json' \
  -d "{\"generation\":$GENERATION}")
GENERATION=$(printf '%s' "$RESET" | jq -er '.generation')
try_sequence
```

You get the same `503`, `503`, `200` output again. Reset rewinds the sequence and
clears its receipts; the new generation prevents old requests from consuming
steps in the replay. A fourth attempt without resetting returns `409` because
the sequence is exhausted. Runs expire after five minutes by default; reset
does not extend that lifetime.

### 4. Clean up

Delete your run:

```sh
curl -fsS -X DELETE "$BASE_URL/runs/$RUN_ID"
```

If you used Docker above, stop the container:

```sh
docker stop --timeout 7 sleepapi
```

For the Rust startup, stop the server with Ctrl-C instead of `docker stop`.

See the [recovery-run guide](docs/recovery-runs.md) for the full contract and
[fixtures and transport faults](docs/response-fixtures.md) for custom responses.

## Run with Docker

The container targets are Linux `amd64` and `arm64`. Use Docker Engine on Linux or Docker
Desktop in Linux-container mode on macOS and Windows; Rust is not needed on the
host. Docker runs the API locally; it does not connect to a hosted SleepAPI service.

CI covers both Linux architectures. Docker Desktop was also checked locally on
macOS; Windows host integration and native Windows builds have not been tested.

### Build the current source

Build locally using Docker's configured platform defaults:

```sh
git clone https://github.com/givtaj/sleepapi.git
cd sleepapi
docker build -t sleepapi:dev .
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 sleepapi:dev
```

The container runs as a non-root user and listens on `0.0.0.0:3000` internally.
The command above exposes it only on your host's loopback address. The same
Dockerfile serves both Intel/AMD and ARM64 hosts. The `dev` tag describes your
local checkout, which may differ from a released version. Building requires
network access to download base images
and Rust dependencies. The Rust compiler stays in the build stage, outside the
runtime image.

For a version-pinned build, use the [quickstart](#1-start-sleepapi).
New releases distribute source and the Dockerfile, not prebuilt registry images.

### Configure and stop the container

After building `sleepapi:dev` above, configure it with environment variables:

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 -e SLEEPAPI_CORS_ORIGINS=http://localhost:5173 sleepapi:dev
```

Stop it from another terminal with `docker stop --timeout 7 sleepapi`. The default
application grace period is five seconds; keep Docker's stop timeout longer than
`SLEEPAPI_SHUTDOWN_GRACE_MS` when overriding that setting. Docker forwards SIGTERM
to the binary running as PID 1.

## Run with Rust

Install Rust 1.94 or newer, then from this directory:

```sh
cargo run --locked
```

The server listens at `http://127.0.0.1:3000` by default.

## Try the API

After starting with Docker or Rust, use another terminal. The `sh` examples in
this document use POSIX shell syntax (macOS/Linux, WSL, or Git Bash):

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

# Expected: curl times out with exit code 28, before the server's 200 response.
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
| `POST /runs/{run_id}/email`, `POST /runs/{run_id}/sms` | Capture one message and execute the next configured response (current source) |
| `GET /runs/{run_id}/messages` | Inspect messages among the 32 most recent admissions |
| `GET /runs/{run_id}/receipts` | Inspect the newest bounded attempt receipts |
| `POST /runs/{run_id}/reset` | Advance generation, restart the sequence and clear receipts |
| `DELETE /runs/{run_id}` | Remove a run and its retained state |

The read-only [metadata endpoint and capability-check example](docs/server-metadata.md)
are included in the **published alpha.6 source** used by the quickstart. The older
alpha.4 source does not contain `/metadata`.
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
SLEEPAPI_CORS_ORIGINS=http://localhost:5173 cargo run
```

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
and exposes `Retry-After`, `WWW-Authenticate`, and `Allow` to JavaScript. Builds
from the current source also expose the fixture's `X-Request-ID` header. Cookie
credentials are not enabled. CORS controls browser access; it is not authentication.

## Configuration

| Environment variable | Default | Meaning |
| --- | --- | --- |
| `SLEEPAPI_ADDR` | `127.0.0.1:3000` | Listen IP and port (IPv6 uses `[::1]:3000`) |
| `SLEEPAPI_MAX_DURATION_MS` | `30000` | Maximum requested wait; `1`–`3600000` |
| `SLEEPAPI_MAX_IN_FLIGHT` | `64` | Shared active-wait limit; `1`–`1024` |
| `SLEEPAPI_SHUTDOWN_GRACE_MS` | `5000` | Time to drain after first Ctrl-C/SIGTERM; `1`–`60000` |
| `SLEEPAPI_CORS_ORIGINS` | Empty | Comma-separated exact frontend origins; empty disables CORS |
| `RUST_LOG` | `sleepapi=info` | Tracing filter |

```sh
SLEEPAPI_ADDR=127.0.0.1:3100 \
SLEEPAPI_MAX_DURATION_MS=60000 \
SLEEPAPI_MAX_IN_FLIGHT=128 \
cargo run
```

If the configured maximum is below the default 400 ms, provide `duration_ms`
explicitly. Invalid configuration stops startup. The server defaults to loopback;
it is a local development tool with no authentication.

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

The alpha smoke command launches and cleans up its own loopback processes. It
checks response correctness, health responsiveness, and capacity recovery and
prints a JSON receipt. The fixed workload and limits are local regression gates;
they do not establish maximum throughput or production capacity.

The retry-client example also launches and cleans up its own server with
`--binary`. It checks bounded retries and reset/replay against the alpha.4 API
contract; it can also target an existing loopback server with `--base-url`.
See [client acceptance](docs/client-acceptance.md) for pinned-release instructions
and the distinction between this example and external client acceptance.

GitHub Actions runs only on Linux. It checks formatting, Clippy, tests, release
builds, and source packaging on stable Rust, and tests the supported minimum Rust
1.94.0. Separate native Linux `amd64` and `arm64` jobs build the Docker image and
verify container HTTP behavior, CORS, and shutdown. CI builds images only for
testing and never pushes them to a registry. See [Releasing](docs/RELEASING.md)
for the source-release checklist. A configured workflow is not evidence that a
release candidate has passed: check the run for the exact release commit.
Process tests cover graceful drain, stalled request bodies, repeated signals,
and blocking work at shutdown.

For benchmarks on a Linux Docker host, sample a running SleepAPI container's
process resources alongside the HTTP client:

```sh
python3 scripts/benchmark-resources.py --container sleepapi \
  --output /tmp/sleepapi-resources.jsonl --max-duration-secs 60
```

The sampler sends no HTTP requests and does not start or stop containers. It
records CPU time, resident process memory, and live OS thread counts every
100 ms. CPU usage of 100% means one logical CPU; resident memory is not total
container memory. Run it on the Docker daemon's Linux host with its host `/proc`
view. Output files must be new. Use `--stop-file PATH` or SIGINT/SIGTERM to end
sampling early. Align samples with the client's measured interval and keep
warmup separate; brief peaks can fall between samples.

For a complete four-method experiment, use the
[October 29 Linux ARM64 benchmark](docs/benchmark-results/2026-10-29-linux-arm64/README.md).
It includes a reproducible Docker namespace runner, raw request/resource samples,
an independent offline verifier, and load, overload, and cancellation results.
This runner works inside a Linux Docker VM without mounting host namespaces or
the Docker socket into a container. Its recorded numbers describe that setup
and workload, not a maximum-capacity guarantee.

Run the container checks locally with Docker and Python 3:

```sh
docker build -t sleepapi:ci .
python3 scripts/docker-smoke.py sleepapi:ci --metadata
```

The code is split into the HTTP contract (`src/lib.rs`), the four waiting
implementations (`src/wait.rs`), environment configuration (`src/config.rs`),
scenario presets (`src/scenario.rs`), error responses (`src/error.rs`),
and server startup/shutdown (`src/main.rs`).

## Release status

**v0.1.1-alpha.6** was published on **25 November 2026 (Europe/Madrid)**.
It combines request validation, capability-client, browser
fixture-header, and Docker smoke cleanup fixes with the opt-in
[`accept_then_drop` lost-final-reply fault](docs/response-fixtures.md#transport-faults).
[All four main CI jobs](https://github.com/givtaj/sleepapi/actions/runs/45592959784)
passed on released commit `0085226a91eb5f5a989de7377bb0e3e35a21d439`.
[Fresh tagged-source verification](docs/release-evidence/2026-11-25-alpha6/README.md)
passed for a default-platform Linux ARM64 Docker build, a native macOS ARM64
install with both lost-reply restart controls, and anonymous release/archive
access. The quickstart now builds that verified source tag locally. No Docker
images or executable assets were published.

The immutable alpha.6 tag retains the preparation-time candidate wording and
alpha.5 quickstart pin. This completion record and updated quickstart are later
documentation on main; they do not move the tag or change its source.

**v0.1.1-alpha.5** was published on **17 November 2026 (Europe/Madrid)** as
source plus a Dockerfile. It adds versioned
[server metadata and capability checks](docs/server-metadata.md) to recovery
runs, exact UTF-8 response fixtures, and HTTP/1.1 transport faults.
[Main CI](https://github.com/givtaj/sleepapi/actions/runs/44051798111) passed all
four jobs on released commit `f10bd4c9551f4617f68e9ba7aa08385e178dff6a`.
[Fresh tagged-source installation and public-access verification](docs/release-evidence/2026-11-17-alpha5/README.md)
passed; the quickstart used that verified tag after its release. No Docker images
were published for alpha.5, and registry image publication remains disabled.

Publication status and platform limits are recorded in the
[GitHub prerelease notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.6).
See the [changelog](CHANGELOG.md), [alpha gates](docs/ALPHA_READINESS.md), and
[release checklist](docs/RELEASING.md) for scope and acceptance thresholds.
Earlier release tags, including [alpha.4](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.4)
and [v0.1.0](https://github.com/givtaj/sleepapi/releases/tag/v0.1.0),
remain available and unchanged.

## License

MIT; see [LICENSE](LICENSE).
