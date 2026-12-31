export type Json = null | boolean | number | string | readonly Json[] | { readonly [key: string]: Json };

export interface Step {
  status: number;
  durationMs?: number;
  /**
   * Encoded as a JSON response fixture, including when a string is supplied.
   * A failing step with `retryAfterSeconds` and no `body` answers with an error in Resend's form.
   */
  body?: Json;
  retryAfterSeconds?: number;
  fault?: "connection_drop" | "accept_then_drop" | { type: "truncated_response"; afterBytes: number };
}

export interface RunConfig {
  email?: readonly Step[];
  sms?: readonly Step[];
  ttlMs?: number;
}

export interface Sms {
  /** Captured from provider sends. */
  from?: string;
  messaging_service_sid?: string;
  content_sid?: string;
  to: string;
  text?: string;
  /** Captured from a Twilio `MediaUrl` or a native `media_urls` list. */
  media_urls?: string[];
}

/** A single address is captured as a string, a list of two or more as an array. */
export type Recipients = string | string[];

export interface Email {
  /** Captured from provider sends. */
  from?: string;
  to: Recipients;
  subject: string;
  /** At least one of `text` and `html` is present. */
  text?: string;
  html?: string;
  cc?: Recipients;
  bcc?: Recipients;
  reply_to?: Recipients;
}

export interface Attempt<C extends "email" | "sms", M> {
  attempt: number;
  channel: C;
  /**
   * Configured response status, or 409 when an idempotency key check refused the send.
   * A transport fault can prevent the client from observing it.
   */
  status: number;
  /** The attempt that first carried this send's `Idempotency-Key`. Absent without a key. */
  idempotency_key_first_used_by?: number;
  /** The attempt that this send repeats. Present only when it was no new email. */
  replays_attempt?: number;
  message: M;
}

export interface Receipt {
  generation: number;
  attempt: number;
  sequence_step: number;
  selected_status_code: number;
  method: string;
  requested_duration_ms: number;
  outcome: "pending" | "completed" | "handler_cancelled" | "wait_failed" | "fault_injected";
  elapsed_ms: number | null;
  fault?: { type: "connection_drop" | "accept_then_drop" } | { type: "truncated_response"; after_bytes: number };
  injection_stage?: "before_headers" | "after_body_prefix";
  injected_body_bytes?: number;
  provider_accepted?: boolean;
  /** The attempt that first carried this request's `Idempotency-Key`. Absent without a key. */
  idempotency_key_first_used_by?: number;
  /** The attempt that this send repeats. Present only when it was no new email. */
  replays_attempt?: number;
}

/** Serializable coordinates for one run on the connected SleepAPI server. */
export interface RunHandle {
  readonly run_id: string;
  readonly generation: number;
}

export interface AttachedSender {
  sendEmail(message: Email, options?: { signal?: AbortSignal }): Promise<Response>;
  sendSms(message: Sms, options?: { signal?: AbortSignal }): Promise<Response>;
}

export interface MessagingRun extends AttachedSender {
  /** Copy the handle for the configured channel while the withRun callback is active. */
  handle(channel: "email" | "sms"): RunHandle;
  /**
   * The address for the provider's own SDK. `ses` and `sns` are the email and SMS
   * services of AWS, and need a SleepAPI server newer than alpha.11.
   */
  providerBaseUrl(provider: "resend" | "twilio" | "ses" | "sns"): string;
  emailAttempts(): Promise<Attempt<"email", Email>[]>;
  smsAttempts(): Promise<Attempt<"sms", Sms>[]>;
  emailReceipts(): Promise<Receipt[]>;
  smsReceipts(): Promise<Receipt[]>;
}

export interface SleepApi {
  /**
   * Both send methods target this handle. The controller owns setup and cleanup.
   * Attaching makes no request, so a stale or missing run shows at the first send.
   */
  attachRun(handle: RunHandle): AttachedSender;
  /**
   * Resolves only if the server has the handle's run at its generation.
   * Gives up after 5 seconds. Passing `signal` replaces that limit.
   */
  checkRun(handle: RunHandle, options?: { signal?: AbortSignal }): Promise<void>;
  withRun<T>(config: RunConfig, callback: (run: MessagingRun) => T | Promise<T>): Promise<T>;
}

export function connect(baseUrl: string | URL, options?: { fetch?: typeof globalThis.fetch }): SleepApi;
