import type { FetchFn, FetchResponseLike } from "../src/index.ts";

export interface RecordedCall {
  url: string;
  method?: string;
  headers: Record<string, string>;
}

export function recordingFetch(
  handler: (call: RecordedCall) => Promise<FetchResponseLike> | FetchResponseLike,
  calls: RecordedCall[] = [],
): FetchFn {
  return async (url, init) => {
    const call: RecordedCall = {
      url,
      method: init?.method,
      headers: { ...(init?.headers ?? {}) },
    };
    calls.push(call);
    return handler(call);
  };
}

export interface StubOptions {
  status?: number;
  statusText?: string;
  json?: unknown;
  text?: string;
  chunks?: Array<string | Uint8Array>;
}

export function stubResponse(opts: StubOptions = {}): FetchResponseLike {
  const status = opts.status ?? 200;
  const bodyText = opts.text ?? (opts.json !== undefined ? JSON.stringify(opts.json) : "");
  const encoder = new TextEncoder();
  const chunks = opts.chunks ?? (bodyText ? [bodyText] : []);
  let idx = 0;
  return {
    ok: status >= 200 && status < 300,
    status,
    statusText: opts.statusText,
    async text() {
      return bodyText;
    },
    async json() {
      if (opts.json !== undefined) return opts.json;
      return JSON.parse(bodyText);
    },
    body: {
      getReader() {
        return {
          async read() {
            if (idx >= chunks.length) return { done: true };
            const chunk = chunks[idx];
            idx += 1;
            return {
              done: false,
              value: typeof chunk === "string" ? encoder.encode(chunk) : chunk,
            };
          },
          async cancel() {},
        };
      },
    },
  };
}
