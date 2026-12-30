import { test, expect } from "nsh/test";
import { ConnectionStore, StreamConnection, loadConnections } from "./client.ts";
import type { FetchFn, FetchResponseLike, StreamEvent } from "./client.ts";

const TOKEN = "secret-token-123";

interface Call { url: string; headers: Record<string, string>; }

function stubResponse(opts: { status?: number; json?: unknown; text?: string; chunks?: unknown[] }): FetchResponseLike {
	const status = opts.status ?? 200;
	let i = 0;
	return {
		ok: status >= 200 && status < 300,
		status,
		statusText: "",
		text: async () => opts.text ?? (opts.json !== undefined ? JSON.stringify(opts.json) : ""),
		json: async () => opts.json,
		body: opts.chunks !== undefined ? {
			getReader: () => ({
				read: async () => i >= opts.chunks!.length ? { done: true, value: undefined } : { done: false, value: opts.chunks![i++] },
				cancel: async () => {},
			}),
		} : null,
	};
}

function recordingFetch(handler: (call: Call, n: number) => Promise<FetchResponseLike>, calls: Call[]): FetchFn {
	let n = 0;
	return async (url, init) => {
		const call: Call = { url: String(url), headers: init?.headers ?? {} };
		calls.push(call);
		return handler(call, n++);
	};
}

async function rejectsWith(p: Promise<unknown>): Promise<unknown> {
	try { await p; } catch (e) { return e; }
	throw new Error("expected rejection");
}

test("stream: reconnect resumes from last global id (query + header), no bare since_seq", async () => {
	const calls: Call[] = [];
	const delays: number[] = [];
	const events: StreamEvent[] = [];
	const enc = new TextEncoder();
	let conn: StreamConnection;
	const fetchFn = recordingFetch(async () => {
		if (calls.length === 1) {
			return stubResponse({ chunks: [enc.encode("id: 41\nevent: TEXT_MESSAGE_CONTENT\ndata: {\"session_id\":\"s1\",\"seq\":9}\n\n")] });
		}
		return stubResponse({ chunks: [enc.encode("id: 42\nevent: X\ndata: {}\n\n")] });
	}, calls);
	conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787",
		token: TOKEN,
		fetchFn,
		sleep: async (ms) => { delays.push(ms); if (delays.length >= 2) conn.stop(); },
		backoff: { initialMs: 100, factor: 2, maxMs: 1000 },
		onEvent: (e) => void events.push(e),
	});
	await conn.start().catch(() => {});
	expect(events.map((e) => e.id)).toEqual(["41", "42"]);
	expect(calls[0].headers.Authorization).toBe("Bearer " + TOKEN);
	expect(calls.length).toBeGreaterThanOrEqual(2);
	const resumed = new URL(calls[1].url).searchParams;
	expect(resumed.get("since_id")).toBe("41");
	expect(resumed.get("since_seq")).toBeNull();
	expect(calls[1].headers["Last-Event-ID"]).toBe("41");
});

test("stream: per-session reconnect sends session_id + updated since_seq", async () => {
	const calls: Call[] = [];
	const delays: number[] = [];
	let conn: StreamConnection;
	const fetchFn = recordingFetch(async () => {
		if (calls.length === 1) return stubResponse({ chunks: ["id: 50\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":12}\n\n"] });
		return stubResponse({ chunks: ["id: 51\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":13}\n\n"] });
	}, calls);
	conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787",
		token: TOKEN,
		fetchFn,
		resume: { sessionId: "s1", sinceSeq: 5 },
		sleep: async (ms) => { delays.push(ms); if (delays.length >= 2) conn.stop(); },
		backoff: { initialMs: 100, factor: 2, maxMs: 1000 },
	});
	await conn.start().catch(() => {});
	const first = new URL(calls[0].url).searchParams;
	expect(first.get("session_id")).toBe("s1");
	expect(first.get("since_seq")).toBe("5");
	const second = new URL(calls[1].url).searchParams;
	expect(second.get("session_id")).toBe("s1");
	expect(second.get("since_seq")).toBe("12");
});

test("reconnect backoff: exponential delays capped at max, errors redacted", async () => {
	const delays: number[] = [];
	const statuses: string[] = [];
	let conn: StreamConnection;
	const fetchFn: FetchFn = async () => { throw new Error("boom Bearer " + TOKEN); };
	conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787",
		token: TOKEN,
		fetchFn,
		sleep: async (ms) => { delays.push(ms); if (delays.length >= 4) conn.stop(); },
		backoff: { initialMs: 100, factor: 2, maxMs: 250 },
		onStatus: (s, e) => { statuses.push(s); if (e) expect(e).not.toContain(TOKEN); },
	});
	await conn.start().catch(() => {});
	expect(delays).toEqual([100, 200, 250, 250]);
	expect(statuses).toContain("error");
	expect(statuses).toContain("connecting");
});

test("stream 401 is terminal (no retry) and redacted", async () => {
	const delays: number[] = [];
	const fetchFn = recordingFetch(async () => stubResponse({ status: 401, text: "unauthorized " + TOKEN }), []);
	const conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787",
		token: TOKEN,
		fetchFn,
		sleep: async (ms) => void delays.push(ms),
	});
	const err = await rejectsWith(conn.start()) as { status: number; message: string };
	expect(err.status).toBe(401);
	expect(err.message).not.toContain(TOKEN);
	expect(delays).toEqual([]);
});

test("store: persisted multi-daemon connections, status transitions, dispatch, disconnect", async () => {
	const { MemoryStorage } = await import("./client.ts");
	const storage = new MemoryStorage();
	const calls: Call[] = [];
	const fetchFn = recordingFetch(async () => stubResponse({ chunks: ["id: 1\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":1}\n\n"] }), calls);
	const store = new ConnectionStore({ storage, fetchFn, sleep: async () => {} });
	const seen: string[] = [];
	store.subscribe((states) => { for (const s of states) seen.push(s.baseUrl + ":" + s.status); });
	const received: StreamEvent[] = [];
	store.addConnection("http://127.0.0.1:8787", TOKEN);
	store.addConnection("http://127.0.0.1:9999", "other-token");
	expect(loadConnections(storage).map((c) => c.baseUrl)).toEqual(["http://127.0.0.1:8787", "http://127.0.0.1:9999"]);
	const off = store.onEvent((_base, e) => { received.push(e); store.disconnect("http://127.0.0.1:8787"); });
	store.connect("http://127.0.0.1:8787");
	for (let i = 0; i < 50 && received.length === 0; i++) await new Promise((r) => setTimeout(r, 5));
	off();
	expect(received.length).toBe(1);
	expect(received[0].sessionId).toBe("s1");
	expect(seen.some((s) => s.endsWith(":connecting"))).toBe(true);
	expect(seen.some((s) => s.endsWith(":connected"))).toBe(true);
	const state = store.getSnapshot().find((s) => s.baseUrl === "http://127.0.0.1:8787");
	expect(state?.status).toBe("disconnected");
	expect(state?.lastEventId).toBe("1");
	expect(JSON.stringify(store.getSnapshot())).not.toContain(TOKEN);
});

test("store bootstrap: fragment token registers same-origin connection", async () => {
	const { MemoryStorage } = await import("./client.ts");
	const storage = new MemoryStorage();
	const store = new ConnectionStore({ storage, fetchFn: async () => stubResponse({}) });
	const replaced: string[] = [];
	const states = store.bootstrap({
		href: "http://127.0.0.1:8787/#token=frag-tok",
		origin: "http://127.0.0.1:8787",
		replaceState: (u) => void replaced.push(u),
	});
	expect(replaced).toEqual(["http://127.0.0.1:8787/"]);
	expect(states.some((s) => s.baseUrl === "http://127.0.0.1:8787")).toBe(true);
	expect(store.listConnections()).toEqual([{ baseUrl: "http://127.0.0.1:8787", token: "frag-tok" }]);
	expect(JSON.stringify(states)).not.toContain("frag-tok");
});

test("stream: unterminated tail at EOF is discarded (cursor not advanced); baseUrl ?token/fragment dropped", async () => {
	const calls: Call[] = [];
	const delays: number[] = [];
	const events: StreamEvent[] = [];
	let conn: StreamConnection;
	const fetchFn = recordingFetch(async () => {
		if (calls.length === 1) {
			return stubResponse({
				chunks: [
					"id: 41\nevent: X\ndata: {}\n\n",
					// Truncated frame: no terminating blank line before EOF.
					"id: 42\nevent: X\ndata: {\"trunc",
				],
			});
		}
		return stubResponse({ chunks: ["id: 43\nevent: X\ndata: {}\n\n"] });
	}, calls);
	conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787/?token=" + TOKEN + "#frag",
		token: TOKEN,
		fetchFn,
		sleep: async (ms) => { delays.push(ms); if (delays.length >= 2) conn.stop(); },
		backoff: { initialMs: 100, factor: 2, maxMs: 1000 },
		onEvent: (e) => void events.push(e),
	});
	await conn.start().catch(() => {});
	// Frame 42 was never dispatched and never became the resume cursor.
	expect(events.map((e) => e.id)).toEqual(["41", "43"]);
	expect(calls[0].url.startsWith("http://127.0.0.1:8787/api/stream")).toBe(true);
	expect(calls[0].url).not.toContain(TOKEN);
	expect(new URL(calls[0].url).searchParams.get("token")).toBeNull();
	expect(new URL(calls[1].url).searchParams.get("since_id")).toBe("41");
	expect(calls[1].headers["Last-Event-ID"]).toBe("41");
	// Stream token is #private too: not accessible/enumerable when dumped.
	expect((conn as unknown as { token?: unknown }).token).toBeUndefined();
	expect(JSON.stringify(conn)).not.toContain(TOKEN);
});
test("stream: out-of-order frames do not regress reconnect cursors", async () => {
	const calls: Call[] = [];
	const delays: number[] = [];
	let conn: StreamConnection;
	const fetchFn = recordingFetch(async () => {
		if (calls.length === 1) {
			return stubResponse({
				chunks: [
					"id: 43\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":9}\n\n",
					"id: 41\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":3}\n\n",
					"id: 42\nevent: X\ndata: {\"session_id\":\"s1\",\"seq\":7}\n\n",
				],
			});
		}
		return stubResponse({ chunks: ["id: 44\nevent: X\ndata: {}\n\n"] });
	}, calls);
	conn = new StreamConnection({
		baseUrl: "http://127.0.0.1:8787",
		token: TOKEN,
		fetchFn,
		sleep: async (ms) => { delays.push(ms); if (delays.length >= 2) conn.stop(); },
		backoff: { initialMs: 100, factor: 2, maxMs: 1000 },
		onEvent: () => {},
	});
	await conn.start().catch(() => {});
	expect(conn.lastEventId).toBe("44");
	expect(conn.seqFor("s1")).toBe(9);
	expect(new URL(calls[1].url).searchParams.get("since_id")).toBe("43");
	expect(calls[1].headers["Last-Event-ID"]).toBe("43");
});