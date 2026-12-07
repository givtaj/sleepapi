import init, { EmbeddedService } from "./pkg/sleepapi_sim.js";

const origin = "http://sleepapi.invalid";
export const embeddedBaseUrl = origin;
let initialization;

function wait(ms, signal) {
  if (signal?.aborted) return Promise.reject(signal.reason);
  if (!ms) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", abort);
      resolve();
    }, ms);
    function abort() {
      clearTimeout(timer);
      reject(signal.reason);
    }
    signal?.addEventListener("abort", abort, { once: true });
  });
}

/** Create a fetch implementation backed by an isolated Rust simulator.
 * Pass wasm bytes in Node or let the generated glue load its sibling .wasm in a browser.
 */
export async function createEmbeddedFetch(wasm) {
  // wasm-bindgen has one module instance and each service has its own state.
  // Concurrent initializations must never swap the module underneath a live service.
  initialization ??= init(wasm === undefined ? undefined : { module_or_path: wasm }).catch(error => {
    initialization = undefined;
    throw error;
  });
  await initialization;
  const service = new EmbeddedService();
  return async function embeddedFetch(input, options) {
    const request = new Request(input, options);
    const url = new URL(request.url);
    if (url.origin !== origin) throw new TypeError("Unexpected embedded SleepAPI origin");
    request.signal.throwIfAborted();
    const bytes = new Uint8Array(await request.arrayBuffer());
    request.signal.throwIfAborted();
    const action = JSON.parse(service.begin(request.method, url.pathname, bytes, performance.now(), request.headers.get("content-type") ?? ""));
    if (action.token) {
      let cancelled = true;
      try {
        await wait(action.delay_ms, request.signal);
        cancelled = false;
      } finally {
        service.finish(JSON.stringify(action.token), performance.now(), cancelled);
      }
    }
    if (!action.reply) throw new TypeError("Connection closed before response headers");
    const { status, headers, body } = action.reply;
    return new Response(status === 204 ? null : body, { status, headers });
  };
}
