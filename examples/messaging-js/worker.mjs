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
          if (response.status === 202) {
            const receipt = await response.json();
            if (typeof receipt?.id === "string" && receipt.id.trim()) {
              return { state: "accepted", id: receipt.id };
            }
            return { state: "needs_reconciliation" };
          }
          await response.arrayBuffer();
        } catch {
          // A lost reply or unreadable acknowledgement leaves the outcome uncertain.
          return { state: "needs_reconciliation" };
        }
        const retryAfter = response.headers.get("retry-after");
        const delayMs = /^\d+$/.test(retryAfter ?? "") ? Number(retryAfter) * 1000 : NaN;
        // Longer delays overflow the single timer used by this example.
        if (response.status === 429 && attempt === 1 && delayMs <= 2_147_483_647) {
          await wait(delayMs);
          continue;
        }
        return { state: "rejected", status: response.status };
      }
    },
  };
}
