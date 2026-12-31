// Serve site/dist on 127.0.0.1, then SITE_PORT=8000 node site/tests/browser.js.
// Requires Playwright with Chromium, or set PW_CHANNEL=chrome for installed Chrome.
const assert = require("node:assert/strict");
const { readdirSync } = require("node:fs");
const path = require("node:path");
const { chromium } = require("playwright");

const port = Number(process.env.SITE_PORT);
assert(Number.isInteger(port) && port > 0 && port <= 65535, "Set SITE_PORT to the static preview port");
const origin = new URL(`http://127.0.0.1:${port}`).origin;
const files = new Set(readdirSync(path.join(__dirname, "../dist"), { recursive: true }));

function checkRecording(report) {
  assert.equal(report.passed, true);
  assert.equal(report.scope, "synthetic worker on loopback");
  assert.equal(report.installed.software.version, "0.1.1-alpha.7");
  for (const [id, decision, count] of [
    ["run-2", "deduplicate", 1],
    ["run-3", "resend_without_checking", 2],
  ]) {
    const run = report.installed.cases.find(item => item.run_id === id);
    assert.equal(run.initial_worker.send.response_bytes, 0);
    assert.equal(run.initial_worker.send.http_status, null);
    assert.equal(run.worker_state_before_restart.status, "ambiguous");
    const poll = run.restarted_worker.polls[0];
    assert.equal(poll.decision, decision);
    const receipts = run.receipts_after_restart.receipts;
    assert.equal(receipts[0].fault.type, "accept_then_drop");
    assert.equal(receipts[0].provider_accepted, true);
    assert.equal(receipts.length, count);
    // The successful retry is a completed HTTP 200, without a second acceptance flag.
    if (count === 2) {
      assert.equal(receipts[1].outcome, "completed");
      assert.equal(poll.send.http_status, 200);
    } else {
      assert.equal(poll.acceptance_source, "sleepapi_receipt");
      assert.equal(poll.send, undefined);
    }
  }
}

async function exercise(mobile) {
  const browser = await chromium.launch({
    channel: process.env.PW_CHANNEL,
    args: mobile ? ["--disable-webgl"] : [],
  });
  const errors = [];
  try {
    const page = await browser.newPage({
      viewport: mobile ? { width: 320, height: 680 } : { width: 1440, height: 900 },
      reducedMotion: mobile ? "reduce" : "no-preference",
      hasTouch: mobile, isMobile: mobile, serviceWorkers: "block",
    });
    page.setDefaultTimeout(10000);
    page.on("pageerror", error => errors.push(error.message));
    page.on("requestfailed", request => errors.push("Failed to load " + request.url()));
    page.on("response", response => {
      if (!response.ok()) errors.push(`${response.status()} ${response.url()}`);
    });
    await page.context().route("**/*", route => {
      const request = route.request();
      const url = new URL(request.url());
      const file = url.pathname.slice(1) || "index.html";
      if (request.method() === "GET" && url.origin === origin && files.has(file)) return route.continue();
      errors.push(`Unexpected request: ${request.url()}`);
      return route.abort();
    });
    await page.context().routeWebSocket("**/*", socket => {
      errors.push(`Unexpected WebSocket: ${socket.url()}`);
      return socket.close();
    });
    // Do not touch the user's clipboard.
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "clipboard", {
        value: { async writeText(text) { window.copied = text; } },
      });
    });
    const activate = selector => mobile ? page.tap(selector) : page.press(selector, "Enter");
    const stage = name => page.waitForSelector(`#demo[data-stage="${name}"]`);
    const fits = async () => assert(await page.evaluate(() =>
      document.documentElement.scrollWidth <= window.innerWidth), "Horizontal page overflow");

    async function checkCopyButtons() {
      for (const button of await page.locator("button[data-copy]:not([data-copy=sdk])").all()) {
        const id = await button.getAttribute("data-copy");
        await activate('[data-copy="' + id + '"]');
        assert.equal(await page.evaluate(() => window.copied), await page.textContent("#" + id));
      }
    }

    // Install only the client, so an SDK the project already uses keeps its version and place.
    async function checkInstall() {
      assert.equal((await page.textContent("#cmd-npm")).trim(),
        "npm install --save-dev @sleepapi/client@0.1.1-alpha.11");
    }

    async function checkAnchors() {
      const bad = await page.evaluate(() => [...document.links]
        .filter(link => link.hash && link.pathname === location.pathname &&
          !document.getElementById(link.hash.slice(1)))
        .map(link => link.href));
      assert.deepEqual(bad, []);
    }

    await page.goto(origin);
    await checkAnchors();
    await page.evaluate(() => document.fonts.ready);
    await stage("send");
    await fits();
    // The recorded result and the trust line are readable before anyone presses Play.
    assert(await page.isVisible(".tally"));
    assert.match(await page.innerText(".tally-retry"), /^2\s+Your customer gets it twice\b/);
    assert.match(await page.innerText(".tally-check"), /^1\s+Sent exactly once\b/);
    assert.match(await page.innerText(".trust"), /Free and open source\.[\s\S]*Nothing leaves it/);
    // Where people can write to us, and what they can expect.
    assert.deepEqual(await page.locator(".questions").locator("h2, p").allInnerTexts(), [
      "Tried it? Tell us where you stopped.",
      "Two lines help: the step you reached, and what happened.",
      "Open an issue on GitHub. Everyone can read it, so leave out passwords and private data.",
      "We read every message, but we can’t promise an answer or a date.",
    ]);
    assert.equal(await page.getAttribute(".questions a", "href"), "https://github.com/givtaj/sleepapi/issues/new/choose");
    await checkInstall();
    // In one line, because Windows PowerShell and cmd don't join lines that end in "\".
    const server = await page.textContent("#cmd-docker");
    assert.match(server, /^docker run --rm --name sleepapi -p 127\.0\.0\.1:3000:3000 ghcr\.io\/givtaj\/sleepapi:\S+$/);
    // A release moves the site's three image pins. The test fails when one is forgotten.
    assert.equal(await page.textContent("#cmd-demo"), `docker run --rm ${server.split(" ").pop()} demo`);
    // An older Resend SDK ignores baseUrl and sends real email, so the warning comes before the promise.
    assert.match(await page.innerText("body"),
      /Node SDK must be version 6\.12\.4 or newer[\s\S]*no real email or SMS is sent/);
    await activate("#play");
    if (!mobile) {
      await page.waitForSelector("#play.pause");
      await activate("#play");
      assert(!await page.locator("#play.pause").count());
      await activate("#play");
      await stage("accepted");
      await stage("lost");
    }
    await stage("decision");
    assert.match(await page.textContent("#worker-state"), /0 bytes/);
    assert(await page.isVisible(".first-receipt"));
    assert(await page.isVisible("#retry") && await page.isVisible("#check"));
    await fits();
    for (const choice of ["retry", "check"]) {
      await activate(`#${choice}`);
      await stage("result");
      assert.equal(await page.getAttribute("#demo", "data-choice"), choice);
      await page.waitForSelector(choice === "retry" ? ".retry-receipt" : ".first-receipt");
      assert.equal(await page.innerText("#provider-state"), choice === "retry" ? "Accepted twice" : "Accepted once");
      const results = await page.innerText("#results");
      assert.match(results, /\b2\s*emails accepted\b/);
      assert.match(results, /\b1\s*email accepted\b/);
      assert.match(await page.innerText("#verdict"), choice === "retry" ? /^Sent twice\.$/ : /^Sent once\.$/);
      await fits();
      if (choice === "retry") {
        await activate("#play");
        await stage("decision");
      }
    }
    await activate("#again");
    await stage("decision");
    await activate("#reset");
    await stage("send");
    assert(await page.isHidden("#results"));
    for (const step of ["accepted", "lost", "decision", "send"]) {
      await activate(`[data-step="${step}"]`);
      await stage(step);
    }

    await checkCopyButtons();
    for (const sdk of ["twilio", "resend"]) {
      if (mobile) await page.tap(`#tab-${sdk}`);
      else await page.press(sdk === "twilio" ? "#tab-resend" : "#tab-twilio", "ArrowRight");
      assert.equal(await page.getAttribute(`#tab-${sdk}`, "aria-selected"), "true");
      const code = page.locator(`#sdk-${sdk} code`).first();
      assert(await code.isVisible());
      await activate('[data-copy="sdk"]');
      assert.equal(await page.evaluate(() => window.copied), await code.textContent());
      await fits();
    }

    const json = await page.locator('a[href$="lost-reply.json"]').first().getAttribute("href");
    const guide = await page.locator('a[href$="guide.html#evidence"]').first().getAttribute("href");
    await page.goto(new URL(guide, origin).href);
    await checkAnchors();
    await checkInstall();
    assert.equal(await page.textContent("#cmd-docker"), server);
    assert.match(await page.innerText("body"), /Node SDK must be version 6\.12\.4 or newer/);
    await checkCopyButtons();
    // If the clipboard is unavailable, selecting plain command text still works.
    await page.evaluate(() => { navigator.clipboard.writeText = async () => { throw Error("unavailable"); }; });
    await activate('[data-copy="cmd-docker"]');
    assert.equal(await page.evaluate(() => getSelection().toString()), await page.textContent("#cmd-docker"));
    for (const id of ["getting-started", "your-worker", "lost-replies", "evidence"]) {
      assert(await page.isVisible(`#${id}`), `Missing guide section #${id}`);
    }
    await fits();
    const response = await page.goto(new URL(json, origin).href);
    checkRecording(await response.json());
    assert.deepEqual(errors, []);
    console.log(mobile ? "Touch, 320px, reduced motion, no WebGL passed" : "Keyboard and desktop passed");
  } finally {
    await browser.close();
  }
}

exercise(false).then(() => exercise(true)).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
