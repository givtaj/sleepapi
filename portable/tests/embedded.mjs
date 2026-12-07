import test from "node:test";
import { assertPortableContract } from "./contract.mjs";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createEmbeddedFetch, embeddedBaseUrl } from "../js/embedded.js";
import { connect } from "../../packages/client/index.js";

const wasm = await readFile(new URL("../js/pkg/sleepapi_sim_bg.wasm", import.meta.url));
const email = { to: "ada@example.test", subject: "Welcome", text: "Hello Ada" };

test("concurrent initializations yield independently scoped stores", async () => {
  const [left, right] = await Promise.all([createEmbeddedFetch(wasm), createEmbeddedFetch(wasm)]);
  const config = { method: "POST", headers: { "content-type": "application/json" },
    body: '{"sequence":[{"status_code":202}]}' };
  const path = embeddedBaseUrl + "/runs";
  const { run_id: id } = await (await left(path, config)).json();
  assert.equal((await right(path + "/" + id + "/messages")).status, 404);
  assert.equal((await left(path + "/" + id, { method: "DELETE" })).status, 204);
});

test("the Node SDK runs against embedded Rust WASM, with independent email and SMS sequences", async () => {
  const fetch = await createEmbeddedFetch(wasm);
  const api = connect(embeddedBaseUrl, { fetch });
  await api.withRun({
    email: [{status:429,retryAfterSeconds:1,durationMs:0}, {status:202,body:{id:"email_123"},durationMs:0}],
    sms: [{status:202,fault:"accept_then_drop",durationMs:0},{status:202,fault:"connection_drop",durationMs:0}],
  }, async run => {
    const first = await run.sendEmail(email);
    assert.equal(first.status,429);
    assert.equal(first.headers.get("retry-after"),"1");
    assert.deepEqual(await (await run.sendEmail(email)).json(),{id:"email_123"});
    assert.deepEqual((await run.emailAttempts()).map(a=>a.message), [email,email]);
    const sms = {to:"+15550100", text:"Hello"};
    await assert.rejects(run.sendSms(sms), /Connection closed/);
    await assert.rejects(run.sendSms(sms), /Connection closed/);
    assert.deepEqual((await run.smsReceipts()).map(r=>r.provider_accepted),[true,false]);
    assert.deepEqual((await run.smsAttempts()).map(a=>a.message),[sms,sms]);
  });
});

test("aborting a delayed lost reply records cancellation without acceptance", async () => {
  const api = connect(embeddedBaseUrl, { fetch: await createEmbeddedFetch(wasm) });
  await api.withRun({email: [{status:202,fault:"accept_then_drop",durationMs:1000}]}, async run => {
    const controller = new AbortController();
    const send = run.sendEmail(email,{signal:controller.signal});
    await new Promise(resolve=>setTimeout(resolve,10));
    assert.equal((await run.emailReceipts())[0].outcome,"pending");
    controller.abort();
    await assert.rejects(send,{name:"AbortError"});
    const [receipt] = await run.emailReceipts();
    assert.equal(receipt.outcome,"handler_cancelled");
    assert.equal(receipt.provider_accepted,undefined);
  });
});

test("embedded fetch validates raw Content-Type, JSON syntax and nested wire shapes", async () => {
  await assertPortableContract(await createEmbeddedFetch(wasm), embeddedBaseUrl);
});
