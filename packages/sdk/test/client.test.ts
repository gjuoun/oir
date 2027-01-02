import { describe, expect, test } from "bun:test";
import type { FetchFn, StreamEvent } from "../src/index.ts";
import {
  BARE_SINCE_SEQ_MESSAGE,
  DEFAULT_SESSIONS_LIMIT,
  OirClient,
  OirError,
} from "../src/index.ts";
import { type RecordedCall, recordingFetch, stubResponse } from "./support.ts";

const BASE = "http://127.0.0.1:8787";
const TOKEN = "tok-123";

function session(id: string) {
  return {
    id,
    created_ns: 1,
    updated_ns: 2,
    head: null,
    head_seq: 0,
    cwd: "/tmp",
    title: id,
    n_events: 0,
    parent_session: "",
    root_session: id,
    spawn_event: null,
    agent: "oir",
    name: "",
    model: "",
    effort: "",
    tokens_in_total: 0,
    tokens_out_total: 0,
    cost_micro_total: 0,
  };
}

async function collect(iterable: AsyncIterable<StreamEvent>): Promise<StreamEvent[]> {
  const out: StreamEvent[] = [];
  for await (const ev of iterable) out.push(ev);
  return out;
}

describe("sessions API", () => {
  test("list always sends an explicit limit (default 1000)", async () => {
    const calls: RecordedCall[] = [];
    const fetchFn = recordingFetch(
      () => stubResponse({ json: { sessions: [session("s1")], count: 1 } }),
      calls,
    );
    const client = new OirClient({ baseUrl: BASE, token: TOKEN, fetch: fetchFn });
    const resp = await client.sessions.list();
    expect(resp.count).toBe(1);
    expect(calls[0].url).toBe(`${BASE}/api/sessions?limit=${DEFAULT_SESSIONS_LIMIT}`);
    expect(calls[0].method).toBe("GET");
    expect(calls[0].headers.Accept).toBe("application/json");
    expect(calls[0].headers.Authorization).toBe(`Bearer ${TOKEN}`);

    await client.sessions.list({ limit: 25 });
    expect(calls[1].url).toBe(`${BASE}/api/sessions?limit=25`);
  });

  test("invalid limit is sent verbatim so the daemon answers 400", async () => {
    const calls: RecordedCall[] = [];
    const client = new OirClient({
      baseUrl: BASE,
      fetch: recordingFetch(
        () => stubResponse({ status: 400, json: { error: "limit must be 1..1000" } }),
        calls,
      ),
    });
    let caught: unknown;
    try {
      await client.sessions.list({ limit: 0 });
    } catch (e) {
      caught = e;
    }
    expect(calls[0].url).toBe(`${BASE}/api/sessions?limit=0`);
    const err = caught as OirError;
    expect(err.status).toBe(400);
    expect(err.code).toBe("bad_request");
    expect(err.message).toContain("limit must be 1..1000");
  });

  test("jobs encodes the session id path segment", async () => {
    const calls: RecordedCall[] = [];
    const client = new OirClient({
      baseUrl: BASE,
      fetch: recordingFetch(
        () =>
          stubResponse({
            json: { root_session: "a/b c", root: null, sessions: [], jobs: [], tree: [] },
          }),
        calls,
      ),
    });
    await client.sessions.jobs("a/b c");
    expect(calls[0].url).toBe(`${BASE}/api/sessions/a%2Fb%20c/jobs`);
  });

  test("Authorization header only when token is non-empty", async () => {
    const calls: RecordedCall[] = [];
    const fetchFn = recordingFetch(
      () => stubResponse({ json: { status: "ok", version: "0.0.16" } }),
      calls,
    );
    await new OirClient({ baseUrl: BASE, fetch: fetchFn }).health();
    await new OirClient({ baseUrl: BASE, token: "", fetch: fetchFn }).health();
    await new OirClient({ baseUrl: BASE, token: TOKEN, fetch: fetchFn }).health();
    expect(calls[0].headers.Authorization).toBeUndefined();
    expect(calls[1].headers.Authorization).toBeUndefined();
    expect(calls[2].headers.Authorization).toBe(`Bearer ${TOKEN}`);
  });

  test("health and version hit /api/health and /api/version", async () => {
    const calls: RecordedCall[] = [];
    const fetchFn = recordingFetch((call) => {
      if (call.url.endsWith("/api/health")) {
        return stubResponse({ json: { status: "ok", version: "0.0.16" } });
      }
      return stubResponse({ json: { version: "0.0.16" } });
    }, calls);
    const client = new OirClient({ baseUrl: BASE, fetch: fetchFn });
    expect(await client.health()).toEqual({ status: "ok", version: "0.0.16" });
    expect(await client.version()).toEqual({ version: "0.0.16" });
    expect(calls.map((c) => c.url)).toEqual([`${BASE}/api/health`, `${BASE}/api/version`]);
  });
});

describe("events.subscribe", () => {
  test("streams SSE frames, drops heartbeats, never flushes a truncated tail", async () => {
    const calls: RecordedCall[] = [];
    const chunks = [
      'id: 1\nevent: X\ndata: {"session_id":"s1","seq":1}\n\n: heart',
      'beat\n\nid: 2\nevent: X\ndata: {"session_id":"s1","seq":2}\n\nid: 3\nevent: X\ndata: {"trunc',
    ];
    const client = new OirClient({
      baseUrl: BASE,
      token: TOKEN,
      fetch: recordingFetch(() => stubResponse({ chunks }), calls),
    });
    expect(await client.ready()).toBe("wasm");
    const events = await collect(client.events.subscribe());
    expect(events.map((e) => e.id)).toEqual(["1", "2"]);
    expect(events[0]).toEqual({
      id: "1",
      globalId: 1,
      event: "X",
      data: { session_id: "s1", seq: 1 },
      raw: '{"session_id":"s1","seq":1}',
      sessionId: "s1",
      seq: 1,
    });
    expect(calls[0].url).toBe(`${BASE}/api/stream`);
    expect(calls[0].headers.Accept).toBe("text/event-stream");
    expect(calls[0].headers.Authorization).toBe(`Bearer ${TOKEN}`);
    expect(calls[0].headers["Last-Event-ID"]).toBeUndefined();
  });

  test("resume: global cursor sends since_id query and Last-Event-ID header", async () => {
    const calls: RecordedCall[] = [];
    const client = new OirClient({
      baseUrl: BASE,
      fetch: recordingFetch(() => stubResponse({ chunks: [] }), calls),
    });
    await collect(client.events.subscribe({ resume: { lastEventId: 41 } }));
    expect(calls[0].url).toBe(`${BASE}/api/stream?since_id=41`);
    expect(calls[0].headers["Last-Event-ID"]).toBe("41");
  });

  test("resume: per-session cursor sends session_id and since_seq", async () => {
    const calls: RecordedCall[] = [];
    const client = new OirClient({
      baseUrl: BASE,
      fetch: recordingFetch(() => stubResponse({ chunks: [] }), calls),
    });
    await collect(client.events.subscribe({ resume: { sessionId: "s1", sinceSeq: 5 } }));
    expect(calls[0].url).toBe(`${BASE}/api/stream?session_id=s1&since_seq=5`);
    expect(calls[0].headers["Last-Event-ID"]).toBeUndefined();
  });

  test("bare sinceSeq throws OirError(400, invalid) before the wire", async () => {
    const calls: RecordedCall[] = [];
    const fetchFn: FetchFn = recordingFetch(() => stubResponse({ chunks: [] }), calls);
    const client = new OirClient({ baseUrl: BASE, fetch: fetchFn });
    let caught: unknown;
    try {
      client.events.subscribe({ resume: { sinceSeq: 5 } });
    } catch (e) {
      caught = e;
    }
    const err = caught as OirError;
    expect(err).toBeInstanceOf(OirError);
    expect(err.status).toBe(400);
    expect(err.code).toBe("invalid");
    expect(err.message).toBe(BARE_SINCE_SEQ_MESSAGE);
    expect(calls.length).toBe(0);
  });

  test("stream error response maps to OirError and redacts the token", async () => {
    const client = new OirClient({
      baseUrl: BASE,
      token: TOKEN,
      fetch: recordingFetch(() =>
        stubResponse({ status: 401, json: { error: `bad token ${TOKEN}` } }),
      ),
    });
    let caught: unknown;
    try {
      await collect(client.events.subscribe());
    } catch (e) {
      caught = e;
    }
    const err = caught as OirError;
    expect(err.status).toBe(401);
    expect(err.code).toBe("unauthorized");
    expect(err.message).not.toContain(TOKEN);
    expect(err.message).toContain("bad token");
  });

  test("stream network failure maps to OirError(0, network)", async () => {
    const client = new OirClient({
      baseUrl: BASE,
      fetch: recordingFetch(() => {
        throw new Error("connection refused");
      }),
    });
    let caught: unknown;
    try {
      await collect(client.events.subscribe());
    } catch (e) {
      caught = e;
    }
    const err = caught as OirError;
    expect(err.status).toBe(0);
    expect(err.code).toBe("network");
    expect(err.message).toContain("connection refused");
  });
});
