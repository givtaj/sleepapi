const providerChannels = { resend: "email", ses: "email", twilio: "sms", sns: "sms" };

// A wrong name would be dropped here, so the server could not refuse it.
function checkOptions(kind, options, known) {
  const unknown = Object.keys(options).find(name => !known.includes(name));
  if (unknown !== undefined) {
    throw new TypeError(`Unknown ${kind} option "${unknown}". Supported are ${known.join(", ")}`);
  }
}

// Resend's SDK reads this as an error. With the body `null` it would report none.
const retryLater = status => ({
  statusCode: status,
  name: status === 429 ? "rate_limit_exceeded" : "application_error",
  message: "Simulated provider asks to retry later.",
});

function sequenceStep(options) {
  checkOptions("step", options, ["status", "durationMs", "body", "retryAfterSeconds", "fault"]);
  const { status, durationMs, body, retryAfterSeconds, fault } = options;
  const step = { status_code: status, duration_ms: durationMs };
  if (body !== undefined || retryAfterSeconds !== undefined) {
    const answer = body === undefined && status >= 400 ? retryLater(status) : body ?? null;
    step.fixture = { content_type: "application/json", body: JSON.stringify(answer) };
    if (retryAfterSeconds !== undefined) {
      if (!Number.isSafeInteger(retryAfterSeconds) || retryAfterSeconds < 0) {
        throw new RangeError("retryAfterSeconds must be a nonnegative integer");
      }
      step.fixture.headers = { "retry-after": String(retryAfterSeconds) };
    }
  }
  if (typeof fault === "string") {
    step.fault = { type: fault };
  } else if (fault !== undefined) {
    checkOptions("fault", fault, ["type", "afterBytes"]);
    step.fault = { type: fault.type, after_bytes: fault.afterBytes };
  }
  return step;
}

async function checkControlResponse(response, operation) {
  if (!response.ok) {
    const body = await response.text();
    throw new Error(`${operation} returned HTTP ${response.status}: ${body}`);
  }
  return response;
}

function runCoordinates(handle) {
  const { run_id: id, generation } = handle ?? {};
  if (typeof id !== "string" || !id || id === "." || id === ".." || /[\t\r\n]/.test(id) ||
      !Number.isSafeInteger(generation) || generation < 1) {
    throw new TypeError("SleepAPI: invalid run coordinates");
  }
  return { path: `/runs/${encodeURIComponent(id)}`, id, generation };
}

/** Connect to the SleepAPI instance used by a test or local application. */
export function connect(baseUrl, { fetch: fetchImpl = globalThis.fetch } = {}) {
  const url = new URL(baseUrl);
  if (!["http:", "https:"].includes(url.protocol) || !url.hostname ||
      url.username || url.password || /[?#]/.test(url.href)) {
    throw new TypeError("Expected an HTTP(S) base URL without credentials, query or fragment");
  }
  const base = url.href.replace(/\/$/, "");
  const request = (path, method, json, signal) => fetchImpl(base + path, {
    method,
    ...(json !== undefined && {
      headers: { "content-type": "application/json" },
      body: JSON.stringify(json),
    }),
    signal,
    redirect: "manual",
  });

  function sender(channelRun) {
    async function send(channel, message, options) {
      const { path, generation } = channelRun(channel);
      return request(`${path}/${channel}`, "POST", { generation, message }, options?.signal);
    }
    return {
      sendEmail: (message, options) => send("email", message, options),
      sendSms: (message, options) => send("sms", message, options),
    };
  }

  function attachRun(handle) {
    const run = runCoordinates(handle);
    return sender(() => run);
  }

  async function checkRun(handle, { signal = AbortSignal.timeout(5_000) } = {}) {
    const { path, id, generation } = runCoordinates(handle);
    // Every build has this route. The embedded and WASI builds have no GET /runs/{id}.
    const response = await request(`${path}/receipts`, "GET", undefined, signal);
    await checkControlResponse(response, "Check run");
    const run = await response.json();
    if (run?.run_id !== id || !Number.isInteger(run.generation)) {
      throw new Error(`Check run ${id} got a reply that is not from SleepAPI`);
    }
    if (run.generation !== generation) {
      throw new Error(`SleepAPI run ${id} generation ${generation} is stale: ` +
        `the server has generation ${run.generation}`);
    }
  }

  async function withRun(config, callback) {
    checkOptions("run", config, ["email", "sms", "ttlMs"]);
    const runs = new Map();
    let active = true;
    function channelRun(channel) {
      if (!active) throw new Error("This SleepAPI test run has closed");
      if (!runs.has(channel)) throw new Error(`Configure a ${channel} sequence first`);
      return runs.get(channel);
    }
    async function snapshot(channel, collection) {
      const { path, id, generation } = channelRun(channel);
      const response = await request(`${path}/${collection}`, "GET");
      await checkControlResponse(response, `Inspect ${channel} ${collection}`);
      const data = await response.json();
      if (data.run_id !== id || data.generation !== generation || !Array.isArray(data[collection])) {
        throw new Error(`Unexpected SleepAPI ${collection} snapshot for ${id} generation ${generation}`);
      }
      return data[collection];
    }
    // A handle can send either channel, so gather this channel from every run.
    async function attempts(channel) {
      const captured = [];
      for (const configured of runs.keys()) {
        const messages = await snapshot(configured, "messages");
        captured.push(...messages.filter(attempt => attempt.channel === channel));
      }
      return captured;
    }
    let result;
    const errors = [];
    try {
      for (const channel of ["email", "sms"]) {
        if (config[channel] === undefined) continue;
        const response = await request("/runs", "POST", {
          sequence: config[channel].map(sequenceStep),
          ttl_ms: config.ttlMs,
        });
        await checkControlResponse(response, `Create ${channel} run`);
        runs.set(channel, runCoordinates(await response.json()));
      }
      if (!runs.size) throw new Error("Configure an email or SMS sequence");
      result = await callback({
        ...sender(channelRun),
        handle(channel) {
          const { id, generation } = channelRun(channel);
          return { run_id: id, generation };
        },
        emailAttempts: () => attempts("email"),
        smsAttempts: () => attempts("sms"),
        emailReceipts: () => snapshot("email", "receipts"),
        smsReceipts: () => snapshot("sms", "receipts"),
        providerBaseUrl(provider) {
          if (!Object.hasOwn(providerChannels, provider)) {
            throw new Error("Supported providers are resend, twilio, ses and sns");
          }
          const { path, generation } = channelRun(providerChannels[provider]);
          return `${base}${path}/providers/${generation}/${provider}`;
        },
      });
    } catch (error) {
      errors.push(error);
    }
    active = false;
    for (const { path } of runs.values()) {
      try {
        const response = await request(path, "DELETE");
        // A run can expire before its callback completes.
        if (response.status !== 404) await checkControlResponse(response, "Delete run");
      } catch (error) {
        errors.push(error);
      }
    }
    if (errors.length === 1) throw errors[0];
    if (errors.length > 1) throw new AggregateError(errors, "SleepAPI run or cleanup failed");
    return result;
  }
  return { withRun, attachRun, checkRun };
}
