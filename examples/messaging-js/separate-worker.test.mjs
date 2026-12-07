import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { connect } from "../../packages/client/index.js";
import { welcomeRetrySequence } from "./welcome-scenario.mjs";

const exec = promisify(execFile);
const cwd = fileURLToPath(new URL("../../", import.meta.url));
const base = process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000";
const email = {
  to: "ada@example.test",
  subject: "Welcome, Ada!",
  text: "Hello Ada, your account is ready.",
};

async function verifyWorker(command, args) {
  // A third step makes an accidental extra send visible in the capture.
  const sequence = [...welcomeRetrySequence(), { status: 503 }];
  await connect(base).withRun({ email: sequence }, async run => {
    const { stdout } = await exec(command, args, {
      cwd,
      env: {
        ...process.env,
        SLEEPAPI_BASE_URL: base,
        SLEEPAPI_RUN: JSON.stringify(run.handle("email")),
      },
      timeout: 240_000,
    });
    assert.deepEqual(JSON.parse(stdout), { state: "accepted", id: "email_123" });
    assert.deepEqual(await run.emailAttempts(), [
      { attempt: 1, channel: "email", status: 429, message: email },
      { attempt: 2, channel: "email", status: 202, message: email },
    ]);
    const receipts = await run.emailReceipts();
    assert.deepEqual(receipts.map(r => [r.selected_status_code, r.outcome]), [
      [429, "completed"], [202, "completed"],
    ]);
  });
}

test("a standalone Node.js worker retries the parent's welcome email once", async () => {
  await verifyWorker(process.execPath, ["examples/messaging-js/standalone-worker.mjs"]);
});

test("a standalone Rust worker retries the parent's welcome email once", async () => {
  await verifyWorker("cargo", [
    "run", "--quiet", "--manifest-path", "clients/rust/Cargo.toml",
    "--locked", "--example", "http_worker", "--", "--attached",
  ]);
});
