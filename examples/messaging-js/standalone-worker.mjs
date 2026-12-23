import { connect } from "../../packages/client/index.js";
import { createWelcomeEmailWorker } from "./worker.mjs";

const { SLEEPAPI_BASE_URL, SLEEPAPI_RUN } = process.env;
if (!SLEEPAPI_BASE_URL || !SLEEPAPI_RUN) {
  throw new Error("Set SLEEPAPI_BASE_URL and SLEEPAPI_RUN from the process that owns the run.");
}

const api = connect(SLEEPAPI_BASE_URL);
const handle = JSON.parse(SLEEPAPI_RUN);
await api.checkRun(handle);
const sender = api.attachRun(handle);
const worker = createWelcomeEmailWorker(sender);
const result = await worker.process({ name: "Ada", email: "ada@example.test" });
console.log(JSON.stringify(result));
