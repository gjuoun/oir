// Errors and token redaction: a daemon token must never reach an error
// message, a status string, or a log line.

export type OirErrorCode =
  | "unauthorized"
  | "not_found"
  | "bad_request"
  | "method_not_allowed"
  | "server_error"
  | "network"
  | "invalid"
  | "http_error";

export const BARE_SINCE_SEQ_MESSAGE =
  "since_seq is a per-session cursor: pass session_id with since_seq, or resume the global stream with Last-Event-ID / since_id";

export function redactToken(token: string | undefined | null, text: string): string {
  let out = text;
  if (token) out = out.split(token).join("[redacted]");
  // Catch any Bearer credential even when it is not the configured token.
  out = out.replace(/Bearer\s+[^\s"',;]+/gi, "Bearer [redacted]");
  return out;
}

export class OirError extends Error {
  readonly status: number;
  readonly code: OirErrorCode;
  constructor(status: number, code: OirErrorCode, message: string) {
    super(message);
    this.name = "OirError";
    this.status = status;
    this.code = code;
  }
  get unauthorized(): boolean {
    return this.status === 401;
  }
}

export function codeForStatus(status: number): OirErrorCode {
  if (status === 400) return "bad_request";
  if (401 === status) return "unauthorized";
  if (status === 404) return "not_found";
  if (status === 405) return "method_not_allowed";
  if (status >= 500) return "server_error";
  return "http_error";
}
