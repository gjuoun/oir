// OirClient: REST + SSE client for the loopback daemon HTTP API.
import { BARE_SINCE_SEQ_MESSAGE, codeForStatus, OirError, redactToken } from "./errors.ts";
import { buildStreamRequest, decodeChunk, normalizeBaseUrl, SseParser } from "./sse.ts";
import type {
  FetchFn,
  FetchResponseLike,
  HealthResponse,
  SessionJobsResponse,
  SessionsResponse,
  StreamEvent,
  StreamResume,
  VersionResponse,
} from "./types.ts";
import { loadParser, type ParserKind, type SdkParser, TsParser, type WasmOptions } from "./wasm.ts";

/** Default root-session limit: the daemon clamps 1..1000 (CLI truth). */
export const DEFAULT_SESSIONS_LIMIT = 1000;

export interface OirClientOptions {
  baseUrl: string;
  token?: string;
  fetch?: FetchFn;
  wasm?: WasmOptions;
}

export interface SessionListOptions {
  limit?: number;
}

export interface SubscribeOptions {
  resume?: StreamResume;
}

export interface OirSessionsApi {
  list(opts?: SessionListOptions): Promise<SessionsResponse>;
  jobs(id: string): Promise<SessionJobsResponse>;
}

export interface OirEventsApi {
  subscribe(opts?: SubscribeOptions): AsyncIterable<StreamEvent>;
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function responseError(resp: FetchResponseLike, token?: string): Promise<OirError> {
  const code = codeForStatus(resp.status);
  let detail = "";
  const rawBody = await resp.text().catch(() => "");
  if (rawBody) {
    try {
      const parsed = JSON.parse(rawBody) as unknown;
      if (
        parsed &&
        typeof parsed === "object" &&
        typeof (parsed as { error?: unknown }).error === "string"
      ) {
        detail = (parsed as { error: string }).error;
      }
    } catch {
      // Non-JSON error body: fall through to the raw text slice.
    }
    if (!detail) detail = rawBody.slice(0, 200);
  }
  if (!detail) detail = resp.statusText ?? "";
  const base = `${code} (${resp.status})`;
  return new OirError(resp.status, code, redactToken(token, detail ? `${base}: ${detail}` : base));
}

export class OirClient {
  readonly baseUrl: string;
  // #private: the credential must not be enumerable/accessible when the
  // client object is logged or dumped.
  #token: string | undefined;
  private readonly fetchFn: FetchFn;
  private readonly wasm: WasmOptions;
  private parser: SdkParser = new TsParser();
  private parserPromise: Promise<SdkParser> | null = null;

  readonly sessions: OirSessionsApi;
  readonly events: OirEventsApi;

  constructor(opts: OirClientOptions) {
    this.baseUrl = normalizeBaseUrl(opts.baseUrl);
    this.#token = opts.token || undefined;
    this.fetchFn = opts.fetch ?? ((url, init) => fetch(url, init));
    this.wasm = opts.wasm ?? {};
    this.sessions = {
      list: (listOpts) => this.listSessions(listOpts),
      jobs: (id) => this.sessionJobs(id),
    };
    this.events = {
      subscribe: (subOpts) => this.subscribe(subOpts),
    };
  }

  /** Parser currently in use ("wasm" once the core has loaded, else "ts"). */
  get parserKind(): ParserKind {
    return this.parser.kind;
  }

  /** Load the wasm core (or the fallback) and report which parser is active. */
  async ready(): Promise<ParserKind> {
    const parser = await this.resolveParser();
    return parser.kind;
  }

  private resolveParser(): Promise<SdkParser> {
    if (!this.parserPromise) {
      this.parserPromise = loadParser(this.wasm).then((parser) => {
        this.parser = parser;
        return parser;
      });
    }
    return this.parserPromise;
  }

  private headers(accept: string): Record<string, string> {
    const headers: Record<string, string> = { Accept: accept };
    if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
    return headers;
  }

  private async requestJson<T>(path: string): Promise<T> {
    const url = `${this.baseUrl}${path}`;
    let resp: FetchResponseLike;
    try {
      resp = await this.fetchFn(url, { method: "GET", headers: this.headers("application/json") });
    } catch (e) {
      throw new OirError(0, "network", redactToken(this.#token, `network error: ${errorText(e)}`));
    }
    if (!resp.ok) throw await responseError(resp, this.#token);
    try {
      return (await resp.json()) as T;
    } catch {
      try {
        return JSON.parse(await resp.text()) as T;
      } catch (e) {
        throw new OirError(
          0,
          "invalid",
          redactToken(this.#token, `invalid JSON response: ${errorText(e)}`),
        );
      }
    }
  }

  private async listSessions(opts: SessionListOptions = {}): Promise<SessionsResponse> {
    const limit = opts.limit ?? DEFAULT_SESSIONS_LIMIT;
    return this.requestJson<SessionsResponse>(
      `/api/sessions?limit=${encodeURIComponent(String(limit))}`,
    );
  }

  private async sessionJobs(id: string): Promise<SessionJobsResponse> {
    return this.requestJson<SessionJobsResponse>(`/api/sessions/${encodeURIComponent(id)}/jobs`);
  }

  async health(): Promise<HealthResponse> {
    return this.requestJson<HealthResponse>("/api/health");
  }

  async version(): Promise<VersionResponse> {
    return this.requestJson<VersionResponse>("/api/version");
  }

  private subscribe(opts: SubscribeOptions = {}): AsyncIterable<StreamEvent> {
    const resume = opts.resume;
    if (resume?.sinceSeq !== undefined && resume.sinceSeq !== null && !resume.sessionId) {
      // Rejected before the wire (the daemon answers a bare since_seq 400).
      throw new OirError(400, "invalid", BARE_SINCE_SEQ_MESSAGE);
    }
    const request = buildStreamRequest(this.baseUrl, resume);
    return {
      [Symbol.asyncIterator]: () => this.streamEvents(request),
    };
  }

  private async *streamEvents(request: {
    url: string;
    lastEventId?: string;
  }): AsyncGenerator<StreamEvent> {
    const parser = await this.resolveParser();
    const headers = this.headers("text/event-stream");
    if (request.lastEventId !== undefined) headers["Last-Event-ID"] = request.lastEventId;
    let resp: FetchResponseLike;
    try {
      resp = await this.fetchFn(request.url, { method: "GET", headers });
    } catch (e) {
      throw new OirError(0, "network", redactToken(this.#token, `network error: ${errorText(e)}`));
    }
    if (!resp.ok) throw await responseError(resp, this.#token);
    if (!resp.body) throw new OirError(0, "invalid", "stream response has no body");
    const sseParser = new SseParser();
    const textDecoder = typeof TextDecoder !== "undefined" ? new TextDecoder() : null;
    const reader = resp.body.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        for (const frame of sseParser.push(decodeChunk(value, textDecoder))) {
          yield this.frameToEvent(parser, frame);
        }
      }
      // Deliberately NO flush at EOF: an unterminated tail is a truncated
      // frame and must not be dispatched (it would advance resume cursors).
    } catch (e) {
      if (e instanceof OirError) throw e;
      throw new OirError(0, "network", redactToken(this.#token, errorText(e)));
    } finally {
      try {
        await reader.cancel?.();
      } catch {
        // Reader already closed.
      }
    }
  }

  private frameToEvent(parser: SdkParser, frame: { id?: string; event: string; data: string }) {
    try {
      return parser.toStreamEvent(frame);
    } catch {
      return new TsParser().toStreamEvent(frame);
    }
  }
}
