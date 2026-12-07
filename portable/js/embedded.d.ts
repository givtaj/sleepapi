export const embeddedBaseUrl: "http://sleepapi.invalid";

/** Create an isolated simulator. Browsers can load the sibling generated .wasm
 * automatically. Node can pass the bytes read from the generated .wasm file.
 */
export function createEmbeddedFetch(wasm?: BufferSource | WebAssembly.Module): Promise<typeof fetch>;
