function sleep(milliseconds) {
  return new Promise(resolve => setTimeout(resolve, milliseconds));
}

// The worker depends only on its sender and clock. The test owns SleepAPI.
export function createWelcomeEmailWorker({ sendEmail, wait = sleep }) {
  return {
    async process({ name, email }) {
      const message = {
        to: email,
        subject: `Welcome, ${name}!`,
        text: `Hello ${name}, your account is ready.`,
      };
      for (let attempt = 1; attempt <= 2; attempt++) {
        let response;
        try {
          response = await sendEmail(message);
        } catch {
          // A lost response leaves delivery uncertain. This worker defers reconciliation.
          return { state: "needs_reconciliation" };
        }
        if (response.status === 202) {
          return { state: "accepted", id: (await response.json()).id };
        }
        const retryAfter = response.headers.get("retry-after");
        await response.arrayBuffer();
        if (response.status === 429 && attempt === 1 && /^\d+$/.test(retryAfter ?? "")) {
          await wait(Number(retryAfter) * 1000);
          continue;
        }
        return { state: "rejected", status: response.status };
      }
    },
  };
}
