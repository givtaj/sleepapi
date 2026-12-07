# Retry-client acceptance example

## Run against an existing server

Start SleepAPI with the [quickstart](../README.md#quickstart-two-failures-then-success).
From the source directory containing `examples/`, run:

```sh
python3 examples/retry-client.py --base-url http://127.0.0.1:3000
```

The [example script](../examples/retry-client.py) needs Python 3.9 or newer
and uses the standard library. It creates and deletes its own runs and leaves
the server running. Use an idle local instance and a direct HTTP/1.1
connection. A proxy that buffers or rewrites deliberately broken responses can
change what the client observes.

The JSON report contains client observations and separate server receipts.
`target_release` names the alpha.4-compatible contract the example exercises.
When you save the report, record the source tag or commit and build method
separately. The example leaves `server_version_verified` set to `false`.

## What passes

- A three-attempt `503 → 503 → 200` sequence delivers exact fixture bytes,
  content types, and configured headers. The example client applies a finite
  retry policy.
- A second sequence closes before response headers, then returns an incomplete
  fixture prefix, then succeeds. The client distinguishes a missing response
  from a truncated body and checks the exact bytes received.
- Reset advances the generation, clears receipts, and repeats each sequence.
  A stale generation is rejected without consuming a step.
- Separate receipt requests correlate each attempt with its run, generation,
  sequence position, and server outcome. Cleanup removes the example's runs.

Unexpected responses, failed assertions, or failed cleanup produce a nonzero
exit. Separate process regressions cover the blocked-stdout reproduction.

## Applying this to your client

Point your worker at a local simulated provider and trigger one synthetic
operation. The run and generation travel in the URL, so the worker can send
its ordinary POST body and its usual `Idempotency-Key` header. Use curl and jq
in the same shell through cleanup.

### 1. Create the run

```sh
base=http://127.0.0.1:3000
unset provider_url
evidence=$(mktemp -d)
curl -fsS "$base/runs" -H 'Content-Type: application/json' -d '{
  "sequence": [
    {"status_code":503,"duration_ms":50},
    {"status_code":503,"duration_ms":50},
    {"status_code":200,"duration_ms":50}
  ]
}' > "$evidence/run.json" &&
  run_id=$(jq -er '.run_id' "$evidence/run.json") &&
  run_url="$base/runs/$run_id" &&
  provider_path=$(jq -er '.provider_path // error("provider_path missing: use a build with provider payload support")' "$evidence/run.json") &&
  provider_url="$base$provider_path" &&
  printf 'Provider POST URL: %s\nEvidence directory: %s\n' "$provider_url" "$evidence"
```

Continue when setup prints a provider URL. After a reset, use the new
`provider_path` returned by the server. Pinned `v0.1.1-alpha.6` lacks this
field. On that version, the [quickstart](../README.md#quickstart-two-failures-then-success)
and Python example above use `POST /runs/{id}/attempts` with
`{"generation":N}` as the body. If setup stopped at the missing field, delete
the run with `curl -fsS -X DELETE "$run_url"`.

### 2. Trigger one operation

Set the worker's test destination to the printed URL. Submit one operation
with its normal synthetic payload (up to 8,192 bytes). Let the worker decide
whether to retry and reuse its operation key on each send. Capture each
status or error, the attempt count, and the final application result. When
the worker finishes, go directly to step 3.

**For a curl control**, start a fresh run from step 1. One curl invocation
retries the same synthetic invoice and header after each `503`. The verbose
trace includes the header value, so use only a synthetic key.

```sh
(
  set -eu
  : "${provider_url:?Step 1 must print a provider URL}"
  printf '%s' '{"event":"invoice.paid","reference":"synthetic-invoice-42"}' > "$evidence/payload.json"
  client_exit=0
  curl -q --noproxy '*' --http1.1 -v --retry 2 --retry-max-time 10 --max-time 5 \
    -H 'Content-Type: application/json' -H 'Idempotency-Key: synthetic-operation-17' \
    --data-binary "@$evidence/payload.json" "$provider_url" \
    --output "$evidence/client-response.json" --write-out 'final_http=%{http_code}\n' \
    > "$evidence/client-result.txt" 2> "$evidence/client-trace.txt" || client_exit=$?
  printf 'exit=%s\n' "$client_exit" >> "$evidence/client-result.txt"
  statuses=$(awk '/^< HTTP\/1\.1 / {print $3}' "$evidence/client-trace.txt" | paste -sd, -)
  printf 'Client observed: %s\n' "$statuses"
  cat "$evidence/client-result.txt"
  test "$client_exit" -eq 0 && test "$statuses" = '503,503,200' &&
    test "$(head -n 1 "$evidence/client-result.txt")" = 'final_http=200'
)
```

### 3. Compare the receipts and clean up

Collect receipts even when the client check fails. For your own worker,
compare the receipt rows with its observed attempts and expected retry
policy. A worker that stops at the first `503` should have one row. The
receipt reports the body length and compares each supplied key with the first
supplied key in the generation. Equal lengths alone cannot establish equal
body contents.

```sh
curl -fsS "$run_url/receipts" > "$evidence/server-receipts.json" &&
jq -e --slurpfile run "$evidence/run.json" '
  select(.run_id == $run[0].run_id and .generation == $run[0].generation)
  | [.receipts[] | {attempt, selected_status_code, outcome, provider_request}]
' "$evidence/server-receipts.json"
```

**For the curl control**, this assertion prints `true` and exits zero only if
the server recorded the expected attempts, statuses, completion, byte counts,
and matching keys for this run and generation.

```sh
jq -e --slurpfile run "$evidence/run.json" --argjson bytes "$(wc -c < "$evidence/payload.json")" '
  .run_id == $run[0].run_id and .generation == $run[0].generation and
  ([.receipts[].attempt] == [1, 2, 3]) and
  ([.receipts[].selected_status_code] == [503, 503, 200]) and
  ([.receipts[].provider_request.idempotency_key] == ["first", "matches_first", "matches_first"]) and
  all(.receipts[]; .generation == $run[0].generation and .sequence_step == .attempt and
      .outcome == "completed" and .provider_request.body_bytes == $bytes)
' "$evidence/server-receipts.json"
```

Once receipts are saved, delete the run. Keep the client observations and
receipt file with the worker's retry policy, platform, server revision, and
build method. Redact keys, headers, and sensitive payloads before sharing.

```sh
curl -fsS -X DELETE "$run_url"
```

Use local synthetic data. An arbitrary application POST needs its own
idempotency policy. A `fault_injected` receipt records server-side injection.
The client trace is the delivery evidence. A `handler_cancelled` receipt records
handler cancellation while already-started blocking work can continue.
See the [fixture and fault limits](response-fixtures.md) and the
[recovery-run contract](recovery-runs.md).

## Run with a locally built binary

```sh
cargo build --release --locked
python3 examples/retry-client.py --binary target/release/sleepapi
```

CI exercises the binary it builds from current source. With `--binary`, the
example starts an owned server on an ephemeral loopback port, drains its logs,
and stops it afterward. The report records the binary's SHA-256.

## Run against the pinned release

To reproduce alpha.4 compatibility, keep the example in your current checkout
and build the immutable `v0.1.1-alpha.4` source in a separate directory. Choose
unused checkout and report paths. Native builds require Rust 1.94 or newer.

```sh
git clone --branch v0.1.1-alpha.4 --depth 1 https://github.com/givtaj/sleepapi.git /tmp/sleepapi-client-alpha4
cargo build --release --locked --manifest-path /tmp/sleepapi-client-alpha4/Cargo.toml
python3 examples/retry-client.py \
  --binary /tmp/sleepapi-client-alpha4/target/release/sleepapi \
  --output /tmp/sleepapi-client-acceptance.json
```

The [self-reported metadata endpoint](server-metadata.md) was added in alpha.5.
The retry example uses the earlier HTTP contract for compatibility.
