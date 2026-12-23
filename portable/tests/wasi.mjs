// Runs the actual WASI HTTP component on jco's shared-instance development host.
import test from "node:test";
import { assertPortableContract } from "./contract.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { text } from "node:stream/consumers";
import { once } from "node:events";
import net from "node:net";
import { setTimeout as pause } from "node:timers/promises";
import { connect } from "../../packages/client/index.js";

test("WASI HTTP preserves the message and receipt across independent SDK calls", { timeout: 60000 }, async t => {
  const socket = net.createServer();
  socket.listen(0, "127.0.0.1");
  await once(socket,"listening");
  const {port} = socket.address();
  await new Promise(resolve => socket.close(resolve));
  const path = fileURLToPath(new URL("../target/wasm32-wasip2/release/sleepapi_sim.wasm", import.meta.url));
  const child = spawn("jco",["serve",path,"--host","127.0.0.1","--port",String(port)], {
    stdio:["ignore","ignore","pipe"], detached:true,
  });
  const errors = text(child.stderr);
  // jco serves in a child Node process. Close both the CLI and its server.
  t.after(() => {
    if (child.pid && child.exitCode === null && child.signalCode === null) {
      process.kill(-child.pid,"SIGTERM");
    }
  });
  const base = "http://127.0.0.1:" + port;
  let ready = false;
  const deadline = Date.now()+45000;
  while (!ready && Date.now() < deadline) {
    if (child.exitCode !== null || child.signalCode !== null) throw new Error(await errors);
    ready = await fetch(base+"/health").then(r=>r.ok,()=>false);
    if (!ready) await pause(100);
  }
  assert.ok(ready,"WASI host failed its readiness check");
  await assertPortableContract(fetch, base);
  const client = connect(base);
  await client.withRun({
    email:[{status:429,retryAfterSeconds:1,durationMs:0},{status:202,body:{id:"email_123"},durationMs:5}],
    sms:[{status:202,body:{id:"sms_123"},durationMs:0}],
  }, async run => {
    await client.checkRun(run.handle("email"));
    const email = { to:"ada@example.test", subject:"Welcome", text:"Hello Ada" };
    const limited = await run.sendEmail(email);
    assert.equal(limited.status,429);
    assert.equal(limited.headers.get("retry-after"),"1");
    assert.deepEqual(await (await run.sendEmail(email)).json(),{id:"email_123"});
    assert.equal((await run.emailReceipts()).length,2);
    assert.deepEqual((await run.emailAttempts()).map(a=>a.message),[email,email]);
    const sms = {to:"+15550100",text:"Your code"};
    assert.deepEqual(await (await run.sendSms(sms)).json(),{id:"sms_123"});
    assert.deepEqual((await run.smsAttempts())[0].message,sms);
  });
  await assert.rejects(client.withRun({email:[{status:202,fault:"accept_then_drop"}]}, async()=>{}),/422/);
});
