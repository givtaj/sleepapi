# Changelog

## Unreleased

- The four run errors that share the code `conflict` (HTTP 409) now also carry
  `error.reason`: `stale_generation`, `sequence_exhausted`,
  `attempt_budget_exhausted` or `generation_space_exhausted`. `error.code` and
  the messages stay as they are. The new field can break a client that refuses
  unknown fields in an error body, or a test that compares a whole `409` body.
  The embedded WebAssembly and WASI HTTP builds do not have it. See
  [Limits and errors](docs/recovery-runs.md#limits-and-errors).
- A retry with the same `Idempotency-Key` now counts as one email on the Resend
  route: it gets the first answer again, as at Resend. The same key with another
  body gets HTTP 409 `invalid_idempotent_request`, and while the first request is
  still running HTTP 409 `concurrent_idempotent_requests`. An empty key, or one
  longer than 256 characters, gets HTTP 400 `invalid_idempotency_key`. A scripted
  failure happens as written, with or without a key.
  The messages and receipts have two new fields: `idempotency_key_first_used_by`
  shows which attempts of a run carried the same key, on every route, and
  `replays_attempt` marks a send that was no new email. The embedded WebAssembly
  and WASI HTTP builds do not have them. `/metadata` reports
  `idempotency_keys: true`. Sends without a key work as before. A test whose
  worker sends a key can notice the change:
  - Two successes in the script: the second send now gets the first answer.
  - One key for different emails: the second email now gets a 409.
  - A comparison of a whole receipt or message entry: the new fields appear.

  See [Retry a Resend email with the same idempotency key](docs/messaging.md#retry-a-resend-email-with-the-same-idempotency-key).
- A send after a run's last scripted step now shows in the run's messages and
  receipts, with status `409`. So a test that counts its worker's sends sees the
  extra ones. Before, such a send got the same `409` answer but was in no list: with
  `429` and `202` in the script, five sends showed as two. A run still lists 32
  sends. When a worker sends in a loop, the later sends are left out, so the first
  ones stay readable. The run's counters stay as they were. A test whose client
  sends more often than the script has steps can fail now, because these lists get
  longer. The embedded engine (`sleepapi-sim`, with its WebAssembly and WASI builds)
  still lists no such send. See
  [Execute the sequence](docs/recovery-runs.md#execute-the-sequence).
- A run now also answers like AWS's email service SES (`SendEmail` of version 2)
  and its SMS service SNS (`Publish` to a phone number), so a test can point the
  real AWS SDK at SleepAPI. It shows what the SDK does by itself: after a lost
  reply it sends again, and one call becomes two messages. In `@sleepapi/client`,
  `providerBaseUrl("ses")` and `providerBaseUrl("sns")` give the addresses. Raw
  and template content, and `Publish` to a topic, are refused. See
  [Send with the AWS SDK](docs/messaging.md#send-with-the-aws-sdk).

## 0.1.1-alpha.11 — 2026-12-25

One command shows a lost reply and its recovery, and a JavaScript or TypeScript worker can check its run handle before it sends.

Three changes can break something you wrote:

- **A script or test that expects the run IDs `run-1`, `run-2` and so on.** Runs
  made with `POST /runs` now get random IDs, so read `run_id` from the response
  instead. `@sleepapi/client` and the Rust HTTP client already do that, and runs
  from a runs file keep their names.
- **In TypeScript, a hand-written object typed as `SleepApi`, such as a test
  double.** The type now has `checkRun()`, so add that method to your object.
- **A test that sends an SMS through the email handle, or an email through the
  SMS handle, and counts the attempts.** `smsAttempts()` and `emailAttempts()`
  now include those sends, so update the lists your test expects.

What changed:

- `sleepapi demo` shows a lost reply and its recovery in one command. It starts
  its own temporary server on your machine, sends it one made-up email and stops
  it again. No real email goes out, and it does not test your own program. From a
  checkout with Rust 1.94 or newer, run `cargo run --locked -- demo`; that needs
  no Docker, `curl` or `jq`.
  See the [quickstart](README.md#quickstart-a-lost-acknowledgement).
- In `@sleepapi/client`, `checkRun(handle)` resolves only if the server has the
  handle's run at its generation, so a worker can find a stale handle before its
  first send. It gives up after 5 seconds; passing `{ signal }` replaces that
  limit. `attachRun()` is unchanged and does not call `checkRun()` for you.
- A run created with `POST /runs` now gets `run-` and a random 12-digit
  number, such as `run-730148226915`. IDs no longer start again at `run-1` when
  SleepAPI restarts, so a handle kept from before a restart gets HTTP 404
  `run not found or expired`, as for an expired run. Before, it could reach a
  new run with the same ID. The IDs are not access control: anyone who sees one
  can still read, reset or delete its run. The embedded WebAssembly and WASI
  HTTP builds make their IDs the same way. Runs from a runs file keep the names
  the file gives them, so a handle kept from before a restart can still reach the
  run that the restart creates again.
  See [Give a separate worker an existing run](docs/messaging.md#give-a-separate-worker-an-existing-run).
- In `@sleepapi/client`, `emailAttempts()` and `smsAttempts()` read every run in
  the test, so an SMS sent through the email handle now appears in
  `smsAttempts()`, and an email sent through the SMS handle in
  `emailAttempts()`. Before, such a send appeared in neither list. Each list
  can be read without configuring its channel's sequence. The server still keeps
  only the 32 newest sends of each run, so older ones are in neither list. A send
  after the last scripted step of the run it goes to gets HTTP 409 and is in
  neither list, as before. To catch an extra send, script one step more than your
  worker should use.
  See [Give a separate worker an existing run](docs/messaging.md#give-a-separate-worker-an-existing-run).
- `sleepapi --version` (or `-V`) prints the name and package version, without
  starting the server.
- The server is built with newer versions of four libraries. `serde_json` 1.0.157
  fixes the advisories RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
  RUSTSEC-2026-0659, and `tokio` 1.53.3 fixes RUSTSEC-2026-0386. `serde` 1.0.230
  and `pin-project-lite` 0.2.19 replace versions that were withdrawn from
  crates.io.

## 0.1.1-alpha.10 — 2026-12-19

A separate worker can join a test's messaging run, and the retry-client example can print a short summary.

- The retry-client example takes `--summary`, which prints each case's observed
  first-run and replay responses and the verified receipt and deleted-run counts
  instead of the JSON report. The default output and `--output` are unchanged.
  See [Retry-client acceptance example](docs/client-acceptance.md).
- Attach a separate JS/TS or Rust worker to a test-owned messaging run using its
  run ID and generation.
  See [Give a separate worker an existing run](docs/messaging.md#give-a-separate-worker-an-existing-run).
- In `@sleepapi/client`, `emailAttempts()` and `smsAttempts()` now return only
  their own channel's messages.
- In `@sleepapi/client`, invalid run coordinates now throw
  `TypeError("SleepAPI: invalid run coordinates")` instead of an `Error` with
  other wording, and run IDs containing tabs or line breaks are rejected.
- In the TypeScript types, `SleepApi` gains `attachRun()` and `MessagingRun`
  gains `handle()`. A hand-written object typed as either must add them.

## 0.1.1-alpha.9 — 2026-12-18

Runs can be loaded from a file at startup, so repeated checks have fixed URLs.

- Load prepared runs from a JSON file at startup. Set `SLEEPAPI_RUNS_FILE` to
  the file's path; each entry is a `POST /runs` body plus a `run_id` of your
  choice, so tests and Compose services can use fixed URLs. The runs last until
  deleted or SleepAPI stops unless an entry sets `ttl_ms`, and a restart creates
  them again from the file. The file can be mounted read-only into a read-only
  container. Any problem in it stops startup with a message naming the entry and
  step. `/metadata` reports the new `runs_file` capability. See
  [Load runs from a file at startup](docs/recovery-runs.md#load-runs-from-a-file-at-startup)
  and the [Compose example](examples/prepared-runs/compose.yaml).
- The Resend and Twilio provider routes accept `latest` as the generation, like
  `/runs/{run_id}/http/latest`, so an SDK base URL keeps working after a reset.
- Startup errors print as one `sleepapi: ...` line instead of a Rust debug
  structure, and a port already in use names the address.

## 0.1.1-alpha.8 — 2026-12-09

The image now reports its own health and rejects unknown arguments.

- The image has a Docker health check, so `docker ps` reports `healthy`, Compose
  `depends_on: condition: service_healthy` works, and GitHub Actions service
  containers wait until the server answers. It runs the new `sleepapi healthcheck`
  command, which requests `/health` from the configured address.
- `sleepapi --help` prints usage, and unknown arguments now exit with status 64
  instead of being ignored.
- Add a `compose.yaml` and document Docker Compose and GitHub Actions use.
- Add the `sleepapi` Rust crate in `crates/sleepapi` for simulating email, SMS
  and other outbound requests in tests. It is published on crates.io as
  [`sleepapi`](https://crates.io/crates/sleepapi).

## 0.1.1-alpha.7 — 2026-12-07

The first release with a prebuilt image: `docker run ghcr.io/givtaj/sleepapi:0.1.1-alpha.7`
for Linux AMD64 and ARM64, and the `@sleepapi/client` npm package.

- Point an unmodified HTTP client at a run. Every request below
  `/runs/{run_id}/http/{generation}` takes the next step, whatever its method,
  path, query or body, so the client no longer has to send a `generation` field.
  Use `latest` as the generation to keep one base URL across resets.
- Accept the real Resend and Twilio send payloads. Resend sends can use `html`,
  several recipients, `cc`, `bcc` and `reply_to`; other fields such as headers,
  attachments and tags are ignored instead of rejected. Twilio sends can use
  `MessagingServiceSid`, `MediaUrl` and `ContentSid`, and other parameters are
  ignored. Provider routes accept bodies up to 256 KiB.
- Submit email and SMS messages to a recovery run, inspect captured content, and test worker retries and lost acknowledgements. The native server also accepts plain-text sends from the Resend and Twilio clients.
- Use SleepAPI from JavaScript, TypeScript or Rust over HTTP. Rust apps can embed the messaging library directly, and browser or Node tests can load its WebAssembly build. A WASI HTTP component serves the complete-response messaging subset. [Messaging guide](docs/messaging.md)
- Releases publish a multi-architecture image at `ghcr.io/givtaj/sleepapi`, with `latest` following the newest release, and publish `@sleepapi/client` to npm with provenance.

## 0.1.1-alpha.6 — 2026-11-25

Published as a [GitHub source prerelease](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.6)
on **25 November 2026 (Europe/Madrid)** at commit
`0085226a91eb5f5a989de7377bb0e3e35a21d439`.
[All four exact-commit CI jobs](https://github.com/givtaj/sleepapi/actions/runs/45592959784)
and [fresh tagged-source installation and public-access checks](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-25-alpha6/README.md)
passed, including both native installed lost-reply restart controls.
Distribution remains source plus a Dockerfile; no Docker images or executable
assets were published. The quickstart now uses alpha.6. The immutable tag retains
preparation-time candidate wording and the alpha.5 pin; this completion record
is a later documentation update on main.

### Fixed

- Reject positional JSON arrays where request bodies, sequence steps, or nested
  fixture/fault configurations require objects. Invalid input must not consume
  an attempt or reset a run's generation; the `sequence` itself remains an array.
- Validate required protocol, wait-method, scenario, and limit declarations in
  the capability-check example. Missing or malformed declarations produce
  `unknown` instead of reporting capability support.
- Expose fixture `X-Request-ID` headers through CORS so allowed browser clients
  can read them.
- Fail Docker smoke verification when cleanup of its owned container cannot be
  confirmed, including after an uncertain launch. Preserve the original smoke
  failure and check container ownership before removal.

### Added

- Add the opt-in `accept_then_drop` recovery fault. It records
  `provider_accepted: true` when injected, before dropping the final HTTP response,
  and requires a supported 2xx status. An injected
  `connection_drop` now records `provider_accepted: false`. Alpha.5 omits this
  field, leaving acceptance unknown. Discover support through `GET /metadata`.
  Clients using `Expect: 100-continue` may receive an interim `100 Continue`.
  Receipts describe simulated acceptance and remain bounded and process-local;
  a missing receipt leaves acceptance unknown.

## 0.1.1-alpha.5 — 2026-11-17

Published as a [GitHub source prerelease](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.5)
on **17 November 2026 (Europe/Madrid)** at commit
`f10bd4c9551f4617f68e9ba7aa08385e178dff6a`.
[All four main CI jobs](https://github.com/givtaj/sleepapi/actions/runs/44051798111)
and [fresh tagged-source installation and public-access checks](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-17-alpha5/README.md)
passed. The public quickstart then used alpha.5 locally from its immutable
source tag. No Docker images were published; registry publication remains disabled.

The earlier [10 November candidate verification](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-10-alpha5/README.md)
remains historical evidence for its recorded commit.

### Added

- A read-only `GET /metadata` endpoint reporting versioned capability metadata
  and configured limits, plus a loopback capability-check client with explicit
  supported, unsupported, and unknown results. The published alpha.4 tag and
  image remain unchanged.
- A runnable Python retry client with bounded retries, exact fixture validation,
  client-observed transport failures, separate receipts, and reset/replay checks.
- Real TCP disconnect regressions for ordinary recovery attempts, covering
  sequence consumption, cancellation/capacity, and reset/deletion cleanup.

### Distribution and onboarding

- Distribute source plus the Dockerfile. The quickstart builds the pinned source
  locally with Docker's configured platform defaults; CI still tests native
  Linux AMD64 and ARM64 images without publishing them.
- Remove the registry-image publication workflow, its helper, and the eight
  publication-only regression tests. Existing alpha.4 images and their release
  evidence remain historical artifacts; new images will not be published.
- A contribution guide and focused bug-report and feature-request templates.

### Documentation

- Correct recovery-run response and receipt descriptions for alpha.4 fixtures
  and transport faults, and document consumer acceptance of the pinned release.
- Add the reproducible Linux ARM64 benchmark and its retained verification
  evidence; its measurements describe the recorded source and workload.

## 0.1.1-alpha.4 — 2026-10-29

### Added

- Exact bounded UTF-8 response fixtures on recovery-run steps, with a content-type
  and header allowlist. Simulation diagnostics remain in separate run receipts.
- Explicit HTTP/1.1 connection-drop and truncated-response faults, with bounded
  injection receipts, shared capacity, and existing run lifecycle guarantees.
- Fixture contract and real TCP fault regressions, plus container smoke coverage.
  See the [fixture and fault API](docs/response-fixtures.md).

## 0.1.1-alpha.3 — 2026-10-28

### Added

- Isolated in-memory recovery runs with finite response sequences, generation
  guards, deterministic assignment at admission, explicit reset/deletion, and
  automatic expiry. Runs share the existing simulation capacity and waiting methods.
- Bounded run, step, lifetime-attempt and receipt storage, with diagnostics that
  cannot be repopulated by late completions after reset, deletion or expiry.
- Recovery-run contract tests and Docker HTTP coverage. See the
  [run API](docs/recovery-runs.md) for limits and cancellation semantics.

## 0.1.1-alpha.2 — 2026-10-28

### Fixed

- Keep HTTP requests and bounded shutdown responsive when stdout stops being
  drained. Use a bounded, lossy logging queue and keep logger teardown under
  the supervisor's grace deadline and second-signal escape.
- Add subprocess regressions with a deliberately saturated stdout pipe for
  request progress, logging teardown, grace expiry, and repeated signals.

### Documentation

- Clarify the historical benchmark inventory, source limits, and requirements
  for reproducing the recorded runs. No new throughput benchmark is claimed.

HTTP behavior is unchanged. Logging uses a bounded, lossy queue; records may be
dropped under pressure and final shutdown logs are best effort. Logger teardown
shares the shutdown deadline, so blocked output can cause exit `2` even after
HTTP work drains. See the [release verification record](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.2).

## 0.1.1-alpha.1 — 2026-10-26

### Fixed

- Prevent a resource-sampler shutdown deadlock when SIGINT or SIGTERM arrives
  during a timed wait; check stop-file requests promptly at long sample intervals.

### Added

- Sampler shutdown regressions and a repeatable real-HTTP alpha acceptance gate
  with response, latency, health, and capacity-recovery thresholds in CI.
- An alpha readiness record and version-independent release procedure that
  preserve the already-published v0.1.0 release.

The API and source-plus-Dockerfile distribution remain the same. This alpha
does not add registry images, native downloads, hosted service, or Windows
verification. See the [release verification record](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.1)
and [acceptance gates](docs/ALPHA_READINESS.md).

## 0.1.0 — 2026-09-30

Initial developer-tool release for simulating HTTP latency and provider failures.

### Added

- Four waiting endpoints: direct Tokio timer, spawned Tokio timer, blocking thread
  sleep, and timed thread parking.
- Generic sleep requests and mock email/SMS operations with configurable delays
  and supported HTTP response statuses.
- Seven scenario presets, including slow providers, client timeouts, rate limits,
  delayed failures, and upstream timeouts.
- Structured simulated errors and API rejections, retry hints, and representative
  authentication and method headers.
- Method/scenario discovery, health checks, request validation, body limits, and
  shared simulation capacity.
- Configurable browser CORS and bounded shutdown on Ctrl-C/SIGTERM.
- A Dockerfile for building a non-root Linux container on AMD64 and ARM64.
- Linux CI covering Rust stable and 1.94.0, native builds for both container
  architectures, and container HTTP/shutdown checks.

### Initial limits

- Email and SMS are labels; no messages are sent and no provider is contacted.
- Requests remain open until completion; there is no background queue or polling API.
- Presets are stateless. Timing is approximate, and cancellation cannot stop an
  already-started blocking thread; the process shutdown deadline still applies.
- This is a local development service without authentication. Docker examples
  expose only the host loopback interface.
- Distribution is source code plus the Dockerfile. Prebuilt registry images,
  native binary downloads, and crates.io publication are outside v0.1.0's scope.
- CI covers Linux AMD64 and ARM64. Docker Desktop was checked on macOS; Windows
  host integration and native Windows builds have not been tested.

Publication and verification are tracked in [the release checklist](docs/RELEASING.md).
