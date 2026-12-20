# Releasing SleepAPI

The current release is **`0.1.1-alpha.10` — published on 19 December 2026**;
see its [scope](ALPHA_READINESS.md#alpha10-release-scope-and-verification) and
[release notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.10).
The last source-only prerelease, `0.1.1-alpha.6` (25 November 2026), combined
the four fixes from PR #26 and the lost-final-reply change from PR #27; see its
[release scope](ALPHA_READINESS.md#alpha6-release-scope-and-verification).
Its [release notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.6)
record the immutable source commit, exact-commit CI, fresh tagged-source
Docker and native installation, both lost-reply restart controls, and anonymous
release/source-access verification.
Releases publish a GHCR image and the npm client; see
[distribution scope](#distribution-scope).

The README quickstart pins the image of the latest published release; step 5
of the [release sequence](#release-sequence) moves the pin after each release.
The immutable alpha.6 tag's docs retain the preparation-time candidate wording
and alpha.5 pin; this later completion record on main does not move that tag.
The earlier [alpha.4 release](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.4)
remains available unchanged; its source does not include `/metadata`.

## Distribution scope

Each GitHub release ships the source and Dockerfile, a multi-architecture image
at `ghcr.io/givtaj/sleepapi`, and the `@sleepapi/client` npm package. Publishing
the release on GitHub starts both publication workflows. Neither runs from a
tag alone, and both refuse a release whose commit lacks a successful main CI run
with all four required jobs.

[`container-images.yml`](../.github/workflows/container-images.yml) builds the
exact release commit natively on Linux AMD64 and ARM64, runs the Docker smoke
test on each image before pushing, publishes the version tag as one index, then
pulls it anonymously on both architectures and smokes it again. It never
rewrites an existing version tag. `latest` moves only when the release is the
newest published version, so rebuilding an older tag cannot move it back.

[`npm-client.yml`](../.github/workflows/npm-client.yml) tests the client at the
release commit and publishes it with npm trusted publishing and provenance. The
client version must equal the `Cargo.toml` version, so bump both when preparing
a release. Rebuilding an older tag publishes under the `backfill` dist-tag
rather than `latest`.

Native binary downloads, crates.io publication of the server, and native
macOS/Windows CI remain outside this track. The separate test library in
`crates/sleepapi` is published on crates.io as [`sleepapi`](https://crates.io/crates/sleepapi)
from `sleepapi-v*` tags; see its [README](../crates/sleepapi/README.md#releasing). A native Rust build requires Rust 1.94 or newer.

### One-time registry setup

Do these once, before the first release that uses the workflows.

- **GHCR:** the `givtaj/sleepapi` package is already public from alpha.4. The
  workflow fails before publishing a version if staging images are not
  anonymously readable. Releases have published an image since alpha.7.
  Alpha.5 and alpha.6 have none, and they lack the email routes the README
  quickstart uses. To publish an existing release later, dispatch
  `Container images` from main with its tag.
- **npm:** create the `sleepapi` npm organization so the `@sleepapi` scope
  exists. npm cannot configure a trusted publisher for a package that does not
  exist yet, so publish the first client version by hand from a release checkout
  (`npm publish --access public --provenance=false` in `packages/client`; npm
  can only generate provenance inside a supported CI runner). Then, in the package's
  settings on npmjs.com, add a trusted publisher: GitHub Actions, repository
  `givtaj/sleepapi`, workflow `npm-client.yml`. Later releases need no token.

## Release evidence

The published `v0.1.1-alpha.6` annotated tag resolves to
[`0085226a91eb5f5a989de7377bb0e3e35a21d439`](https://github.com/givtaj/sleepapi/commit/0085226a91eb5f5a989de7377bb0e3e35a21d439).
All four jobs passed in [main CI run 45592959784](https://github.com/givtaj/sleepapi/actions/runs/45592959784):
100 Rust tests on each toolchain, 43 Python tests on stable, and native Linux
AMD64/ARM64 Docker checks. [Fresh tagged-source verification](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-25-alpha6/README.md)
passed a default-platform Linux ARM64 Docker build and smoke, retry/reset/replay,
and a native macOS ARM64 install with both lost-reply restart controls. Anonymous
release/API/TAR/ZIP access and final release-note readback passed. All 565 tracked
source files matched the released commit. No images or executable assets were
published. Local AMD64, Windows, and customer acceptance were not run.

The following alpha.5 records remain historical and are separate from alpha.6.

The published `v0.1.1-alpha.5` annotated tag resolves to
[`f10bd4c9551f4617f68e9ba7aa08385e178dff6a`](https://github.com/givtaj/sleepapi/commit/f10bd4c9551f4617f68e9ba7aa08385e178dff6a).
All four jobs passed in
[main CI run 44051798111](https://github.com/givtaj/sleepapi/actions/runs/44051798111)
on that exact commit: Rust stable, Rust 1.94.0, native Linux AMD64 Docker and
native Linux ARM64 Docker.
[Fresh tagged-source verification](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-17-alpha5/README.md)
passed using Docker's default Linux ARM64 platform on macOS ARM64, including
metadata, HTTP, fixtures, faults, retry/reset/replay and shutdown. The GitHub
prerelease and tagged-source archives were verified without authentication.
These results cover the released tag; later documentation commits do not change
its source or inherit its exact-commit CI result.

The reviewed alpha.5 candidate
`856e01e8165c1f71add9a1869a6b73fad8a816c0` passed
[PR CI run 42798848230](https://github.com/givtaj/sleepapi/actions/runs/42798848230).
PR #20 merged it as
[`0646bfabe75e3cb29d48883e13057635c176a770`](https://github.com/givtaj/sleepapi/commit/0646bfabe75e3cb29d48883e13057635c176a770)
with an identical tree.
[Main CI run 42817521918](https://github.com/givtaj/sleepapi/actions/runs/42817521918)
passed Rust stable, Rust 1.94.0 and both native Linux Docker jobs on that exact
merge commit. This includes 96 Rust and 37 Python tests after removal of eight
container-publication tests and their tooling. Those results established source
integration; the final release and installation evidence is recorded above.

[PR #21](https://github.com/givtaj/sleepapi/pull/21) subsequently reconciled the
integration records as
[`de5627693c1ac24372bf209110d9acd2c11d1585`](https://github.com/givtaj/sleepapi/commit/de5627693c1ac24372bf209110d9acd2c11d1585).
All four jobs passed in its
[main CI run 42823594104](https://github.com/givtaj/sleepapi/actions/runs/42823594104).
The [10 November clean-source verification](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-10-alpha5/README.md)
downloaded that commit anonymously, matched all 551 source files, built with
`--pull --no-cache` using Docker's default Linux ARM64 platform, and passed
metadata, HTTP, recovery/replay, fixtures, transport faults and shutdown checks.
This is candidate-installation evidence, not a tagged-release installation.

For each future release, the release-documentation merge needs its own green
main CI on the resulting commit. Record that final SHA and CI URL in the PR
completion evidence and, after publication is approved, the release notes.
Do not create another commit solely to insert its own SHA. If publication moves
to a different date, update the planned date and revalidate the resulting commit
before tagging.

The historical verification record is in the [v0.1.0 GitHub release notes](https://github.com/givtaj/sleepapi/releases/tag/v0.1.0), published on 2026-09-30 (Europe/Madrid):
each new release must likewise record the full released commit SHA, a successful
CI run on that SHA, fresh tagged-source build results, and platform limitations.
The release tag and CI run must refer to the same commit. A local check or a workflow file alone is not release evidence.

The [alpha.1 release record](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.1)
contains its 39-test and installation evidence. Alpha.2 added three blocked-stdout
regressions, bringing the Rust suite to 42 tests; the
[alpha.3 release](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.3)
added 16 recovery-run tests for a total of 58. Alpha.4's fixture and transport
release has 86 Rust tests. Its merged implementation baseline
`535301ac7c4d2adcc6a8d33a6f121c71d5247d96` passed all four jobs in
[main CI run 40883400744](https://github.com/givtaj/sleepapi/actions/runs/40883400744).
Final alpha.4 publication evidence belongs to its
[release record](https://github.com/givtaj/sleepapi/releases/tag/v0.1.1-alpha.4).
Never recreate or move a published tag. Windows host integration and native
Windows builds have not been tested.

The container smoke script checks health, scenario discovery returning seven
entries, timed failures on all four waiting routes, CORS, protocol headers,
recovery-run sequencing, receipts, generation guards, reset and deletion,
exact fixtures, connection drops and truncated responses, normal exit `0`,
and deadline exit `2` for an incomplete request. Rust tests
also cover preset definitions, validation, concurrency, cancellation, and parking
through early wakes. These checks are functional verification, not a throughput
benchmark or proof of production-scale capacity. For alpha.5 and later, pass `--metadata`
to also check metadata and the capability client. Omit that flag for alpha.4,
whose `/metadata` route returns `404`. For releases after alpha.7, also pass
`--healthcheck` to require the image's Docker health check. Without that flag,
an image that defines a health check must still report healthy. Verify the image built from a fresh
tagged-source checkout before announcing the source release.

Use this checklist for each release and include the final results in its notes:

| Required check | Completion evidence |
| --- | --- |
| Release candidate committed and pushed | Full commit SHA and source link |
| Linux / Rust stable | Successful CI job including formatting, lint, all Rust/Python tests (100/43 in the alpha.6 release), build, alpha smoke, retry-client example, installed lost-reply controls, and packaging |
| Linux / Rust 1.94.0 | Successful CI job including lint, tests, and build |
| Docker / linux/amd64 | Successful native build and container smoke checks, including `--metadata` for alpha.5 and later |
| Docker / linux/arm64 | Successful native build and container smoke checks, including `--metadata` for alpha.5 and later |
| Tag matches the tested commit | Annotated tag resolves to the same full SHA |
| Fresh public installation works | New tagged checkout, local Docker build, HTTP and shutdown checks |
| Native lost-reply check for tags shipping `accept_then_drop` | Passing [installed-binary check](#verify-lost-replies-on-a-tagged-installation) with its tag, commit and JSON report |
| Source release is publicly available | GitHub release and source archive URLs work without authentication |

## Release sequence

1. **Prepare and review one candidate.** Choose a new, unused version and match
   `Cargo.toml` and the root package in `Cargo.lock`. Keep its changelog entry
   marked unreleased until publication is scheduled. Update candidate scope and
   readiness, while retaining the currently published release in the quickstart.
   Open a PR and require review plus passing CI on its exact head. This is the
   stopping point for candidate preparation; it does not merge or publish.

2. **After merge approval, finalize and merge, then require green `main` CI.**
   Set the actual planned release date and reconcile publication wording before
   the final commit. Check
   [.github/workflows/ci.yml](../.github/workflows/ci.yml) on the final commit:
   Linux / Rust stable, Linux / Rust 1.94.0, Docker / linux/amd64, and Docker /
   linux/arm64 must all succeed. Record the full commit SHA and CI run URL. A
   failed job blocks the release; a fix creates a new candidate that needs CI.
   Example inspection commands:

   ```sh
   git rev-parse HEAD
   gh run list --repo givtaj/sleepapi --workflow ci.yml --branch main --limit 5
   ```

   Match the run's commit to the candidate; do not rely only on the latest green
   badge or on local test results. This workflow runs for `main` pushes and pull
   requests, not tag pushes.

3. **After tag/release approval, tag the exact green commit.** Set
   `SLEEPAPI_RELEASE_VERSION` to the chosen Cargo version and
   `SLEEPAPI_RELEASE_TAG="v${SLEEPAPI_RELEASE_VERSION}"`. Create and push that
   new annotated tag. Verify `git rev-parse "${SLEEPAPI_RELEASE_TAG}^{commit}"`
   equals the SHA recorded in step 2. Never move a published tag; a fix needs a
   new version.

4. **Verify the published source path before announcing the release.** In a
   fresh directory, use the README's version-pinned clone and Docker commands,
   substituting the chosen source tag. Build the checkout using Docker's default
   platform and a local image tag:

   ```sh
   docker build -t sleepapi:dev .
   python3 scripts/docker-smoke.py sleepapi:dev --metadata --healthcheck
   ```

   Confirm `GET /health` returns `{"status":"ok"}` and a POST simulation waits
   and returns its documented JSON; the smoke script checks these behaviors and
   metadata against the locally built image.

   This needs Docker and Python 3. The test creates and cleans up only its own
   temporary containers. Also check the GitHub source archive contains the
   Dockerfile, `Cargo.lock`, `src/`, and `LICENSE`; the build must not depend on
   an existing `target/` directory or local secrets.

   For a release that includes `accept_then_drop`, also run the
   [native installed-binary check](#verify-lost-replies-on-a-tagged-installation)
   from this checkout.

5. **Publish the approved GitHub release using the tested tag.** Use the tag as
   the title, summarize the changes and limits, and link the README's Docker
   instructions. Alpha.1 to alpha.6 were marked as prereleases; alpha.7 to
   alpha.10 were published as full releases, and the newest one carries the
   `Latest` label. Do not tick the prerelease box unless the owner asks for it.
   [GitHub provides source archives](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases).
   Publishing the release starts `container-images.yml` and `npm-client.yml`.
   After both succeed and the image pulls anonymously, move every pin to the
   new version. This finds the image pins (including `compose.yaml`), the npm
   pins on the site and the release links:

   ```sh
   git grep -nE 'ghcr\.io/givtaj/sleepapi:[0-9]|@sleepapi/client@[0-9]|releases/tag/v[0-9]'
   ```

   Move the pins to the new version in the README, `compose.yaml`, the docs and
   examples, and `site/dist`. Update the site test that asserts the npm
   command (`site/tests/browser.js`), the "Project status" lines in the README,
   and the current-release line at the top of this file. Leave the older
   release links, which are history.

6. **Record completion.** Put the released commit, successful CI run, release URL,
   and fresh-install result in the GitHub release notes linked from the
   readiness record. This avoids changing the immutable release commit merely
   to insert its own SHA. Creating a release is a publication step; updating
   these documents alone does not perform it.

## Verify lost replies on a tagged installation

Run this check from the fresh tagged checkout in step 4, with
`SLEEPAPI_RELEASE_TAG` set to the tag from step 3. It requires Rust 1.94 or
newer and Python 3.9 or newer. The probe starts the installed binary on a
loopback port and stops it when the check finishes.

```sh
(
  set -e
  : "${SLEEPAPI_RELEASE_TAG:?Set SLEEPAPI_RELEASE_TAG to the release tag}"
  test "$(git rev-parse HEAD)" = "$(git rev-parse "refs/tags/${SLEEPAPI_RELEASE_TAG}^{commit}")"
  verify_dir=$(mktemp -d)
  echo "Tagged installation evidence in $verify_dir"
  echo "$SLEEPAPI_RELEASE_TAG" > "$verify_dir/tag.txt"
  git rev-parse HEAD > "$verify_dir/commit.txt"
  cargo install --locked --path . --root "$verify_dir/install" --target-dir "$verify_dir/target"
  python3 -B scripts/verify-lost-reply.py --installed-binary "$verify_dir/install/bin/sleepapi" \
    > "$verify_dir/lost-reply.json"
)
```

Keep the tag, commit, installed binary SHA-256, platform and passing JSON report
with the release evidence. Require distinct worker PIDs, receipts correlated to
the same run/generation/attempt, `deleted_and_absent` cleanup for both owned runs,
and owned-server exit `0`. The
probe requires the installed server to advertise `accept_then_drop: true` via
`GET /metadata`. In each case a synthetic worker sends one direct HTTP/1.1
request without `Expect: 100-continue`, receives zero response bytes, and
restarts. An injected `connection_drop` records `provider_accepted: false`.
The restarted worker retries once and consumes the following success step.
An injected `accept_then_drop` records `provider_accepted: true`. The
restarted worker leaves the success step unused through all three polls.
The SleepAPI process stays running during each worker restart; restarting the
server clears its process-local runs and receipts. Missing or evicted receipts
leave acceptance unknown. This control verifies simulated acceptance, not
completion by a real provider. Docker smoke does not replace this native gate.

The [candidate comparison](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-23-lost-reply/README.md)
passed on macOS ARM64 against published alpha.5. The
[alpha.6 tagged installation](https://github.com/givtaj/sleepapi/blob/evidence/docs/release-evidence/2026-11-25-alpha6/README.md)
subsequently passed both native installed controls. Each future tag containing
this feature needs a fresh installation report for its own revision.

## Local checks when implementation changes

Run the same checks used by CI before preparing the final release commit:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo +1.94.0 test --locked
cargo build --release --locked
python3 -B -m unittest discover -s scripts -p 'test_*.py' -v
python3 scripts/alpha-smoke.py --binary target/release/sleepapi
python3 examples/retry-client.py --binary target/release/sleepapi
cargo package --locked
docker build -t sleepapi:ci .
python3 scripts/docker-smoke.py sleepapi:ci --metadata --healthcheck
```

`cargo package` checks source packaging; it does not publish to crates.io. Run it
from a clean committed checkout. The full CI workflow additionally lints/builds
on Rust 1.94.0 and builds/tests the Dockerfile on both native Linux architectures.

## Publication record

This is a checklist template, not current publication status. Copy it into the
GitHub release notes and fill every field from actual results:

- Candidate version and tag: pending; full commit SHA: pending.
- Exact-commit `main` CI URL and all four required job results: pending.
- Alpha smoke JSON receipt in the stable CI log: pending.
- Annotated tag target equals the tested SHA: pending.
- Fresh tagged-source Docker build and smoke, platform, date: pending.
- Fresh tagged native install, binary SHA-256, both lost-reply restart controls and owned-resource cleanup: pending for tags shipping `accept_then_drop`.
- Signed-out release and source-archive verification: pending.
- Metadata-enabled smoke and capability-client results on the locally built image: pending.
- Distribution: source plus Dockerfile, the GHCR image and the `@sleepapi/client` npm package; Windows remains unverified.

A green PR run makes the candidate reviewable. After merging, require a green
`main` run for the resulting commit before tagging. Any subsequent source,
version, workflow, or documentation edit creates a new candidate. A published
tag is immutable: source corrections use a new version. Later documentation
updates on main do not change the released source. If installation fails,
stop publication and build the previously verified source tag locally while
preparing a new version.
