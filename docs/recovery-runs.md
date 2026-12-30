# Deterministic recovery runs

Recovery runs are included from **`v0.1.1-alpha.3`**. Publication and verification
are recorded in the [prerelease notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.3).
Earlier releases do not include this API.

A recovery run gives one synthetic client test its own finite response sequence,
such as HTTP `503`, `503`, then `200`. Each admitted attempt receives a sequence
position before waiting. A reset starts that sequence again in a new generation.
Existing `/sleep` and `/simulate` routes keep their stateless behavior.

From **`v0.1.1-alpha.4`**, steps support optional `fixture` and `fault` fields. See
[response fixtures and transport faults](response-fixtures.md) for their
contract and limits; alpha.3 supports only the original JSON steps.

Runs are volatile, process-local state. Restarting SleepAPI loses every run and
receipt. To have the same runs ready after every start, with IDs you choose,
[load them from a file](#load-runs-from-a-file-at-startup). Run identifiers are
not secrets or credentials. SleepAPI has no authentication: keep it on a trusted
local interface. A run must be used with the same server process that created it.

## Create a run

`GET /runs` reports `active_runs` and the fixed run limits. It does not enumerate
run identifiers.

```sh
curl -sS http://127.0.0.1:3000/runs \
  -H 'Content-Type: application/json' \
  -d '{"sequence":[{"status_code":503,"duration_ms":50},{"status_code":503,"duration_ms":50},{"status_code":200,"duration_ms":50}],"ttl_ms":300000}'
```

`POST /runs` returns `201` with the new run's identifier and generation. Each
sequence step requires `status_code`; `duration_ms` defaults to `400` and
`method` defaults to `tokio_sleep`. The other methods are `tokio_spawn`,
`thread_sleep`, and `thread_park`. Status and duration validation follows the
existing simulation rules. The entire sequence is validated before creating a
run; unknown fields are rejected.

Creation, inspection, and reset return the same summary fields:

| Field | Meaning |
| --- | --- |
| `run_id` | Server-generated identifier, such as `run-730148226915` |
| `generation` | Current generation, starting at 1 |
| `attempts_started` | Lifetime admitted attempts across all generations |
| `generation_attempts` | Admitted attempts in the current generation |
| `ttl_ms` | Lifetime selected at creation; `null` for a run from a runs file that sets no `ttl_ms` |
| `expires_in_ms` | Remaining lifetime at the snapshot, rounded down to milliseconds; `null` when the run does not expire |
| `sequence` | Fully resolved steps, including default delay and method |
| `retained_receipts` | Number of currently retained receipts |

Save the returned `run_id` and `generation`. Attempts and resets both take a JSON
object with a named `generation` field, such as `{"generation":1}`. Current-source
builds reject a positional array such as `[1]` with `422` before changing the run.
The examples below use `run-730148226915`
and `1`; replace them with the values returned by your server.

```sh
RUN_ID=run-730148226915
GENERATION=1
```

`ttl_ms` is a fixed lifetime measured from creation, not an idle timeout. Activity
and reset do not extend it.

## Execute the sequence

Every attempt supplies the generation it expects. For the run above, these three
requests return `503`, `503`, and `200`, respectively:

```sh
for attempt in 1 2 3; do
  curl -i -sS "http://127.0.0.1:3000/runs/${RUN_ID}/attempts" \
    -H 'Content-Type: application/json' \
    -d "{\"generation\":${GENERATION}}"
done
```

`POST /runs/{run_id}/attempts` accepts only the expected generation; the chosen
step defines the response status, delay, and waiting method. Without a fixture
or fault, its response uses the simulation JSON contract with run, generation,
attempt, and sequence correlation metadata. A fixture replaces that body with
exact bytes; a fault deliberately prevents a complete response. In either case,
retrieve correlation metadata through the separate receipts endpoint. `attempt`
and `sequence_step` are both one-based within the current generation; use
`(run_id, generation, attempt)` to identify an attempt across resets. Provider
failures are simulated responses, not errors in run management.

On current source, posting to the run's `/email` or `/sms` route also submits
the application payload. These routes share the sequence with `/attempts`.
Read `/messages` to see which payload belongs to each admitted attempt.
[Messaging contract and SDK examples](messaging.md#native-wire-contract)

The sequence is finite. A fourth attempt against the three-step example receives
a structured `409` API error; it does not silently repeat the final success.
Create a new run or reset the existing one to exercise the sequence again.

In releases after alpha.11, the run lists such an attempt too, with status `409`:
in its [receipts](#bounded-receipts) and, for a message, in `/messages`. So a test
sees a client that sends too often. `attempts_started` and `generation_attempts`
don't count it.

## Point an unmodified client at a run

Current source also serves each run under a base URL that any HTTP client can
use without a request body. Configure the client's base URL as:

```text
http://127.0.0.1:3000/runs/{run_id}/http/{generation}
```

Every `GET`, `HEAD`, `POST`, `PUT`, `PATCH` or `DELETE` to that URL, or to any
path below it, is one attempt. SleepAPI ignores the client's own path, query,
headers and body, so a client that calls `{base}/v1/orders?id=7` gets the same
step it would get from `/attempts`. In releases after alpha.11, one header is
recorded: the receipts show which attempts carried the same `Idempotency-Key`.
The answer is the script's, with or without it. Browser preflight (`OPTIONS`)
requests are not attempts.

The generation in the path works like the one in an `/attempts` body: after a
reset, a request to the old generation receives `409` and consumes nothing. To
keep one base URL across resets, for example in an environment variable read
once at startup, use `latest` instead of a number. A `latest` request always
uses the generation that is current when it is admitted.

```sh
BASE="http://127.0.0.1:3000/runs/${RUN_ID}/http/latest"
curl -i -sS "$BASE/v1/orders?id=7" -X POST -H 'Content-Type: application/json' -d '{"item":1}'
```

Check for the `run_base_url` capability in [`/metadata`](server-metadata.md)
before relying on this route.

## Inspect and reset

```sh
curl -sS "http://127.0.0.1:3000/runs/${RUN_ID}"
curl -sS "http://127.0.0.1:3000/runs/${RUN_ID}/receipts"

curl -sS "http://127.0.0.1:3000/runs/${RUN_ID}/reset" \
  -H 'Content-Type: application/json' \
  -d "{\"generation\":${GENERATION}}"
```

Use the generation returned by reset for subsequent attempts and resets. A
request with a stale generation receives `409` and consumes no attempt. This
prevents a delayed retry from silently entering the next test generation.

Reset advances the generation, clears retained receipts, forgets idempotency
keys, and rewinds the sequence. It does not replenish the run's lifetime attempt
budget, extend its expiry, or cancel already-admitted work. Such work keeps its
original generation and selected response; late completion or cancellation cannot
populate the new generation's receipts.

Delete a run when the test finishes:

```sh
curl -i -sS -X DELETE "http://127.0.0.1:3000/runs/${RUN_ID}"
```

Deletion returns `204` with no body and removes the run and its retained
receipts. It requires no generation body and deletes the currently stored run,
even if another caller has reset it. It does not cancel admitted work. A late result cannot recreate the deleted run. Expired runs have the same
lookup behavior as absent runs: `404`. Expiry is enforced using a monotonic
clock on run operations and attempt cleanup; expired entries are pruned before
new runs compete for capacity. There is no independent background sweeper.

## Load runs from a file at startup

Runs files work from alpha.9 on. A server that supports them reports
`runs_file: true` in [`/metadata`](server-metadata.md).

For checks you repeat often, list the runs in a JSON file and set
`SLEEPAPI_RUNS_FILE` to its path. SleepAPI creates them at startup, before it
starts listening, with the IDs you choose, so your test configuration can hold
fixed URLs such as `http://127.0.0.1:3000/runs/payments-flaky/http/latest`.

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

Each entry in `runs` is the body you would send to `POST /runs`, plus a `run_id`:

| Field | Rule |
| --- | --- |
| `run_id` | Required. 1 to 64 letters, digits, `-`, `_` or `.`, starting with a letter or digit. Unique within the file. `run-` followed by a number is left for runs created with `POST /runs` |
| `sequence` | Required. Validated as in `POST /runs`, including fixtures, faults and `SLEEPAPI_MAX_DURATION_MS` |
| `ttl_ms` | Optional. Omitted, the run lasts until it is deleted or SleepAPI stops, and its summary shows `ttl_ms` and `expires_in_ms` as `null`. Set, the run expires that many milliseconds (1 to 3,600,000) after startup |

The file holds at most 64 runs and 1 MiB, and unknown fields are rejected. It
is read once at startup; restart SleepAPI to pick up changes. A runs file run
otherwise behaves like any other run: it starts at generation 1, has the same
1,024-attempt lifetime budget and 32 receipts, and counts toward the limit of
64 stored runs. Deleting one removes it until the next start.

Any problem with the file stops startup with exit status 1 and one line on
standard error that names the entry and step:

```text
sleepapi: invalid SLEEPAPI_RUNS_FILE /etc/sleepapi/runs.json: runs[0] "payments-flaky": sequence[2]: duration_ms must be in 0..=30000
```

When the runs are created, the log shows
`created prepared runs from SLEEPAPI_RUNS_FILE` with their IDs. Check one with
`curl -fsS http://127.0.0.1:3000/runs/payments-flaky`; `404` means the server
did not load it.

### Mount the file in Docker

Mount the file read-only and set the variable to its path inside the
container. The container can stay read-only:

```sh
docker run --rm --name sleepapi -p 127.0.0.1:3000:3000 --read-only -v "$PWD/runs.json:/etc/sleepapi/runs.json:ro" -e SLEEPAPI_RUNS_FILE=/etc/sleepapi/runs.json ghcr.io/givtaj/sleepapi:0.1.1-alpha.11
```

The image runs as user 65532, so the file must be readable by all users
(`chmod 644`). If the host path does not exist, Docker creates an empty directory there and
startup reports `Is a directory`. For Docker Compose, see the
[prepared-runs example](../examples/prepared-runs/compose.yaml) and
[Load prepared runs at startup](../README.md#load-prepared-runs-at-startup).

### Repeat a check

Only the run definitions come from the file. Attempts, receipts, captured
messages and resets stay in memory, and `persistent_runs` stays `false`. To
start a run's sequence again between checks, reset it:

```sh
RUN=http://127.0.0.1:3000/runs/payments-flaky
GENERATION=$(curl -fsS "$RUN" | jq -er '.generation')
curl -fsS "$RUN/reset" -H 'Content-Type: application/json' \
  -d "{\"generation\":$GENERATION}"
```

Clients configured with `/http/latest` or `/providers/latest/...` follow the
reset without a URL change. `/attempts`, `/email` and `/sms` need the new
generation in their body. To start every run from the file again, with a fresh
attempt budget, restart SleepAPI, for example `docker compose restart sleepapi`.

## Concurrent attempts and cancellation

An attempt consumes a position only after its request is valid, its expected
generation matches, and it has obtained a shared simulation-capacity slot. The
server assigns the position atomically under the run-state lock. This ordering
is the reservation order, not network arrival order or response completion order.
No run-state lock is held while waiting.

Concurrent attempts get distinct positions. A later, shorter step can finish
before an earlier, longer step without changing either assignment. Different
runs have separate sequence state but share the same simulation capacity with
the stateless routes. Creating, inspecting, resetting, and deleting runs do not
consume simulation slots.

Invalid requests, stale generations, exhausted sequences, and rejected capacity
admission consume no position. Once admitted, an attempt is consumed even if its
handler is cancelled; cancellation does not roll the sequence back. Async waits
release their capacity when cancelled. An already-started blocking wait can
continue and retain its capacity slot after its handler disappears, as on the
stateless routes. The process shutdown deadline still applies.

## Bounded receipts

`GET /runs/{run_id}/receipts` returns `run_id`, `generation`, and a `receipts`
array. Each receipt contains `generation`, `attempt`, `sequence_step`,
`selected_status_code`, `method`, `requested_duration_ms`, `outcome`, and
`elapsed_ms`. Run ID comes from the enclosing object.

Outcomes are `pending`, `completed`, `handler_cancelled`, `wait_failed`, or
`fault_injected`. Fault receipts also describe the injection stage and byte
count; see the [fault diagnostics contract](response-fixtures.md#transport-faults).
Current source adds `provider_accepted` to injected pre-header drop receipts
for the [simulated acceptance scenario](response-fixtures.md#simulate-acceptance-with-a-lost-response).
In releases after alpha.11, a request with an `Idempotency-Key` adds
`idempotency_key_first_used_by`, and a repeat adds `replays_attempt`. When the
Resend route refuses a send with `409` because of its key, `selected_status_code`
is `409` instead of the step's status, and `fault` is absent. See
[Retry a Resend email with the same idempotency key](messaging.md#retry-a-resend-email-with-the-same-idempotency-key).
In the same releases, a request after the last step has a receipt with
`selected_status_code` `409` and `requested_duration_ms` `0`. Its `attempt` and
`sequence_step` go on counting past the last step.
`elapsed_ms` is `null` while pending; afterwards it records server-side time
since reservation, including scheduling. The selected status is the configured
simulation response; it does not become a different status when a wait fails.
A selected `503` can have outcome `completed`: the simulated failure was produced
successfully. A waiting-task failure instead produces a structured HTTP `500` API
error and a `wait_failed` receipt, if that receipt is still retained.

Receipts describe the assigned step and the server-side attempt outcome. They
are diagnostics, not a durable event log. A completed attempt means the server
finished its simulation and prepared a response; it does not prove that the
client received the response. A handler-cancellation outcome does not prove that
already-started blocking work stopped.

Only the most recent 32 admitted attempts per run are retained, in assignment
order. Older receipts can be evicted while their work is still running. Later
completion does not reinsert an evicted receipt. Reset clears receipts, and
expiry or deletion removes the run's diagnostic state. Retrieve the bounded
snapshot before cleanup if a test needs to retain it externally.

## Limits and errors

| Bound | Limit and behavior |
| --- | --- |
| Stored live runs | 64 per server process, including runs from a runs file; expired runs are pruned before applying the limit; full capacity rejects creation with `429` |
| Sequence | 1–64 steps; empty or oversized sequences are rejected |
| Lifetime admitted attempts | 1,024 per run across all generations; reset does not replenish this budget; further attempts return `409` |
| Retained receipts | Most recent 32 per run; older records are evicted. Requests after the last step evict one record at most, so a client in a loop doesn't push out what the script answered |
| Lifetime | `ttl_ms` defaults to 300,000; accepted range is 1–3,600,000 ms |
| Step delay | Existing `SLEEPAPI_MAX_DURATION_MS` limit; default 30,000 ms |
| Shared active waits | Existing `SLEEPAPI_MAX_IN_FLIGHT` limit; default 64 slots |
| Request body | Existing 8 KiB JSON-body limit, including run creation |

Run-count, step-count, attempt, and receipt bounds are fixed in this initial
implementation. Request-level TTL can select a shorter lifetime within the
stated range. Expiry and deletion can remove run state while admitted waits are
still active; these waits remain covered by shared capacity and shutdown limits.

Malformed JSON returns `400`, missing or unsupported JSON content type returns
`415`, invalid schema or values return `422`, and oversized request bodies return
`413`. Unknown or expired runs return `404`; stale generations, exhausted
sequences, and exhausted lifetime attempt budgets return `409`. A full run store
rejects creation with `429` and error code `rate_limited`. Shared
simulation-capacity rejection returns `429` with error code `capacity_exceeded`.
Both `429` responses carry `Retry-After: 1`.

The server's run-state `409` errors all have the error code `conflict`. In
releases after alpha.11, `error.reason` tells them apart. Later releases can add
reasons, so treat an unknown or missing one as a plain `conflict`. The embedded
WebAssembly and WASI HTTP builds have neither `error.code` nor `error.reason`.

| `error.reason` | What happened | What to do next |
| --- | --- | --- |
| `stale_generation` | The request names a generation that is not the run's current one | Read the run and use its `generation` for new requests. Do not resend a request from before the reset |
| `sequence_exhausted` | Every step of the current generation is used | If your client should have stopped by now, this extra request is the bug. Otherwise reset the run, which clears its receipts and messages, or create one with more steps |
| `attempt_budget_exhausted` | The run has used its 1,024 lifetime attempts | Create a new run, or restart SleepAPI if the run comes from a runs file |
| `generation_space_exhausted` | The run cannot be reset again | Create a new run, or restart SleepAPI if the run comes from a runs file |

For attempts, JSON validation happens first, then shared-capacity admission,
then run lookup and generation/budget checks. When every simulation slot is busy,
`429` therefore takes precedence over a missing-run `404` or a run-state `409`.
When the lifetime attempts and the steps are both used up, the reason is
`attempt_budget_exhausted`. None of these rejections consumes a sequence
position. API errors have `simulated: false`, distinct from a selected simulated
`503` or other failure.

From alpha.4, optional [fixtures and transport faults](response-fixtures.md)
extend recovery steps while keeping diagnostics in separate bounded receipts.
For a runnable client that retries failures and checks reset/replay, see the
[client acceptance example](client-acceptance.md).
