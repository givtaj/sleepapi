import { connect } from "../../packages/client/index.js";
import { createWelcomeEmailWorker } from "./worker.mjs";

const { SLEEPAPI_BASE_URL, SLEEPAPI_RUN } = process.env;
if (!SLEEPAPI_BASE_URL || !SLEEPAPI_RUN) {
  throw new Error("Set SLEEPAPI_BASE_URL and SLEEPAPI_RUN from the process that owns the run.");
}

const sender = connect(SLEEPAPI_BASE_URL).attachRun(JSON.parse(SLEEPAPI_RUN));
const worker = createWelcomeEmailWorker(sender);
const result = await worker.process({ name: "Ada", email: "ada@example.test" });
console.log(JSON.stringify(result));
