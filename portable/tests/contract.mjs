import assert from "node:assert/strict";

export async function assertPortableContract(fetch, base) {
  function post(path, body, contentType = "application/json") {
    return fetch(base + path, { method: "POST", headers: { "content-type": contentType }, body });
  }
  const config = '{"sequence":[{"status_code":202,"duration_ms":0}]}';
  assert.equal((await post("/runs", config, "text/plain")).status, 415);
  assert.equal((await post("/runs", '{"sequence":[')).status, 400);
  for (const step of [
    '{"status_code":202,"fixture":["some text"]}',
    '{"status_code":202,"fault":{"type":"accept_then_drop","oops":5}}',
    '{"status_code":202,"fixture":{"body":"ok","headers":{"retry-after":"1","retry-after":"2"}}}',
  ]) {
    assert.equal((await post("/runs", '{"sequence":[' + step + ']}')).status, 422);
  }
  const { run_id: id } = await (await post("/runs", config)).json();
  const path = "/runs/" + id;
  try {
    assert.equal((await post(path + "/sms", '{"generation":1,"message":["to","text"]}')).status, 422);
    assert.equal((await post(path + "/sms", '{"generation":1,"message":{"to":"a","to":"b","text":"hi"}}')).status, 422);
    const valid = '{"generation":1,"message":{"to":"a","text":"hi"}}';
    assert.equal((await post(path + "/sms", valid, "text/plain")).status, 415);
    assert.equal((await post(path + "/sms", valid)).status, 202);
    const { messages } = await (await fetch(base + path + "/messages")).json();
    assert.equal(messages.length, 1);
  } finally {
    await fetch(base + path, { method: "DELETE" });
  }
}
