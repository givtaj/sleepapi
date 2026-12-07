# Choose a SleepAPI client test

Start with the [first request](../README.md#make-your-first-request) to get a
local server running. Use a preset when each request should behave the same
way. Use a recovery run to serve different responses on successive attempts.
Your client decides when to retry or give up.

| What do you want to test? | What to look for | Example |
| --- | --- | --- |
| Did my email or SMS worker retry the right message? | Inspect the recipient and text for each submission, then check whether the worker retried or deferred an ambiguous send. | [JS, TS and Rust messaging](messaging.md) |
| Does the UI show a loading state? | With `slow_provider`, the request stays open for about two seconds before HTTP 200. | [Delay presets](../README.md#scenarios) |
| Can my client distinguish its own deadline from a gateway timeout? | A short client deadline gives curl exit 28. With `upstream_timeout` and enough time, the client receives HTTP 504. | [Compare the two timeouts](#compare-the-two-timeouts) |
| Can my client read a retry delay? | A simulated HTTP 429 carries a one-second `Retry-After` header. | [Rate-limit request](../README.md#make-your-first-request) |
| Will my application recover after two failures? | Trigger one operation. If your policy retries twice, compare its 503, 503, 200 responses with three server receipts. | [Connect your client](client-acceptance.md#applying-this-to-your-client) |
| Does my parser handle the provider's exact response? | The status, headers, whitespace and UTF-8 bytes match the fixture you supplied. | [Exact fixture responses](response-fixtures.md#exact-fixture-responses) |
| Can my client recover from a broken HTTP/1.1 response? | The example client observes a connection close before headers, then a short body, then a complete response. | [Run the retry client](../README.md#watch-a-client-retry) |
| What if the provider accepted a request and the reply was lost? | Two attempts can look identical on the wire. The receipt for `accept_then_drop` records simulated acceptance. A missing receipt leaves acceptance unknown. | [Lost-reply controls](response-fixtures.md#simulate-acceptance-with-a-lost-response) |
| Does the running server support the feature I need? | The capability check reports `supported`, `unsupported`, or `unknown` before you create a run. | [Check server capabilities](server-metadata.md#try-the-current-source) |

## Compare the two timeouts

With the server running at its defaults, give curl half a second to wait for a
response that takes three seconds.

```sh
curl -sS --max-time 0.5 http://127.0.0.1:3000/sleep/tokio \
  -H 'Content-Type: application/json' -d '{"scenario":"client_timeout"}'
```

Expect curl to report error 28 before it receives response headers. Now let
the server send a gateway timeout response.

```sh
curl -sS -i http://127.0.0.1:3000/sleep/tokio \
  -H 'Content-Type: application/json' -d '{"scenario":"upstream_timeout"}'
```

After about two seconds, look for HTTP 504 and `error.code` set to
`upstream_timeout`.

For endpoint shapes and configuration, see the [HTTP contract](../README.md#http-contract)
and [server settings](../README.md#configuration). For the builds, platforms,
and synthetic clients checked on the alpha.6 source tag, see the
[tagged-source verification record](release-evidence/2026-11-25-alpha6/README.md).
