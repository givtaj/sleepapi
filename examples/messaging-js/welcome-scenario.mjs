export function welcomeRetrySequence(retryAfterSeconds = 1) {
  return [
    { status: 429, retryAfterSeconds, durationMs: 0 },
    { status: 202, body: { id: "email_123" }, durationMs: 0 },
  ];
}
