import { test, expect } from "nsh/test";
import {
	DaemonClient,
	DaemonError,
	MemoryStorage,
	SseParser,
	backoffDelay,
	bootstrapFromFragment,
	buildStreamRequest,
	loadConnections,
	parseFragmentToken,
	parseSseFrames,
} from "./client.ts";
import type { FetchFn, FetchResponseLike } from "./client.ts";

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

async function rejectsWith(p: Promise<unknown>): Promise<DaemonError> {
	try { await p; } catch (e) { return e as DaemonError; }
	throw new Error("expected rejection");
}

test("REST: Bearer header, sessions list/detail/events/jobs URLs", async () => {
	const calls: Call[] = [];
	const fetchFn = recordingFetch(async (call) => {
		if (call.url.endsWith("/events?since_seq=3&limit=10")) return stubResponse({ json: { session_id: "s1", since_seq: 3, events: [], next_since_seq: 3, has_more: false } });
		if (call.url.endsWith("/jobs")) return stubResponse({ json: { root_session: "s1", root: null, sessions: [], jobs: [], tree: [] } });
		if (call.url.includes("/api/sessions/s1")) return stubResponse({ json: { id: "s1" } });
		return stubResponse({ json: { sessions: [{ id: "s1" }], count: 1 } });
	}, calls);
	const client = new DaemonClient({ baseUrl: "http://127.0.0.1:8787/", token: TOKEN, fetchFn });
	const list = await client.listSessions(5);
	expect(list.count).toBe(1);
	expect(calls[0].url).toBe("http://127.0.0.1:8787/api/sessions?limit=5");
	expect(calls[0].headers.Authorization).toBe("Bearer " + TOKEN);
	const one = await client.getSession("s1");
	expect(one.id).toBe("s1");
	expect(calls[1].url).toBe("http://127.0.0.1:8787/api/sessions/s1");
	const events = await client.getSessionEvents("s1", { sinceSeq: 3, limit: 10 });
	expect(events.next_since_seq).toBe(3);
	expect(calls[2].url).toBe("http://127.0.0.1:8787/api/sessions/s1/events?since_seq=3&limit=10");
	await client.getSessionJobs("s1");
	expect(calls[3].url).toBe("http://127.0.0.1:8787/api/sessions/s1/jobs");
});

test("401 without token: unauthorized error, no Authorization sent", async () => {
	const calls: Call[] = [];
	const fetchFn = recordingFetch(async () => stubResponse({ status: 401, json: { error: "unauthorized" } }), calls);
	const client = new DaemonClient({ baseUrl: "http://127.0.0.1:8787", fetchFn });
	const err = await rejectsWith(client.listSessions());
	expect(err instanceof DaemonError).toBe(true);
	expect(err.status).toBe(401);
	expect(err.kind).toBe("unauthorized");
	expect(calls[0].headers.Authorization).toBeUndefined();
});

test("401 with token: error text never contains the token", async () => {
	const fetchFn = recordingFetch(async () => stubResponse({ status: 401, text: "unauthorized: Bearer " + TOKEN }), []);
	const client = new DaemonClient({ baseUrl: "http://127.0.0.1:8787", token: TOKEN, fetchFn });
	const err = await rejectsWith(client.listSessions());
	expect(err.status).toBe(401);
	expect(err.message).not.toContain(TOKEN);
});

test("network errors are redacted", async () => {
	const fetchFn: FetchFn = async () => { throw new Error("dial failed for Bearer " + TOKEN + " (" + TOKEN + ")"); };
	const client = new DaemonClient({ baseUrl: "http://127.0.0.1:8787", token: TOKEN, fetchFn });
	const err = await rejectsWith(client.listSessions());
	expect(err.message).not.toContain(TOKEN);
	expect(err.message).toContain("[redacted]");
});

test("SSE parser: frames split across chunks, heartbeat comments dropped", () => {
	const parser = new SseParser();
	const frames = [
		...parser.push("id: 41\nev"),
		...parser.push("ent: TEXT_MESSAGE_CONTENT\ndata: {\"contentDelta\":\"he"),
		...parser.push("llo\"}\n\n: heartbeat\n\n"),
		...parser.push("id: 42\nevent: CUSTOM\ndata: {\"a\":1}\ndata: {\"b\":2}\n\n"),
	];
	expect(frames).toEqual([
		{ id: "41", event: "TEXT_MESSAGE_CONTENT", data: "{\"contentDelta\":\"hello\"}" },
		{ id: "42", event: "CUSTOM", data: "{\"a\":1}\n{\"b\":2}" },
	]);
});

test("SSE parser: CRLF frames and flush of unterminated tail", () => {
	const frames = parseSseFrames("id: 7\r\nevent: X\r\ndata: hi\r\n\r\nid: 8\ndata: tail");
	expect(frames).toEqual([
		{ id: "7", event: "X", data: "hi" },
		{ id: "8", event: "message", data: "tail" },
	]);
});

test("stream URL: global resume uses since_id, never bare since_seq", () => {
	const global = buildStreamRequest("http://127.0.0.1:8787/", { sinceId: 41 });
	expect(global.url).toBe("http://127.0.0.1:8787/api/stream?since_id=41");
	expect(global.lastEventId).toBe("41");
	expect(new URL(global.url).searchParams.get("since_seq")).toBeNull();
	expect(() => buildStreamRequest("http://127.0.0.1:8787", { sinceSeq: 9 })).toThrow();
});

test("stream URL: per-session resume carries session_id with since_seq", () => {
	const perSession = buildStreamRequest("http://127.0.0.1:8787", { sessionId: "s 1", sinceSeq: 9, sinceId: 41 });
	const params = new URL(perSession.url).searchParams;
	expect(params.get("session_id")).toBe("s 1");
	expect(params.get("since_seq")).toBe("9");
	expect(params.get("since_id")).toBe("41");
});

test("backoffDelay: exponential and capped", () => {
	expect([0, 1, 2, 3, 4].map((a) => backoffDelay(a, { initialMs: 100, factor: 2, maxMs: 250 }))).toEqual([100, 200, 250, 250, 250]);
});

test("fragment bootstrap: #token= stored by origin and stripped; ?token= ignored", () => {
	expect(parseFragmentToken("http://h/?token=query-tok")).toBeNull();
	expect(parseFragmentToken("http://h/?token=query-tok#other=1")).toBeNull();
	expect(parseFragmentToken("http://h/#token=frag-tok")).toBe("frag-tok");

	const storage = new MemoryStorage();
	const replaced: string[] = [];
	const result = bootstrapFromFragment({
		href: "http://127.0.0.1:8787/#token=frag-tok&x=1",
		origin: "http://127.0.0.1:8787",
		replaceState: (u) => void replaced.push(u),
	}, storage);
	expect(result?.token).toBe("frag-tok");
	expect(replaced).toEqual(["http://127.0.0.1:8787/"]);
	expect(storage.getItem("oir.daemon.token:http://127.0.0.1:8787")).toBe("frag-tok");
	expect(loadConnections(storage)).toEqual([{ baseUrl: "http://127.0.0.1:8787", token: "frag-tok" }]);

	const storage2 = new MemoryStorage();
	const replaced2: string[] = [];
	const none = bootstrapFromFragment({
		href: "http://127.0.0.1:8787/?token=query-tok",
		origin: "http://127.0.0.1:8787",
		replaceState: (u) => void replaced2.push(u),
	}, storage2);
	expect(none).toBeNull();
	expect(replaced2).toEqual([]);
	expect(loadConnections(storage2)).toEqual([]);
});

test("SSE parser: CRLF split across chunks (CR at chunk end) does not split the frame", () => {
	const parser = new SseParser();
	const frames = [
		...parser.push("id: 9\r\ndata: line1\r"),
		...parser.push("\ndata: line2\r\n\r\n"),
	];
	expect(frames).toEqual([{ id: "9", event: "message", data: "line1\nline2" }]);
	// A lone trailing CR held back from one chunk joins the next chunk
	// as a plain line break, and flush (whole-body helper) still works.
	const p2 = new SseParser();
	expect(p2.push("data: a\r")).toEqual([]);
	expect(p2.push("data: b\r\r")).toEqual([]);
	expect(p2.flush()).toEqual([{ event: "message", data: "a\nb" }]);
});

test("DaemonClient: token is #private (not dumped) and baseUrl query/fragment are dropped", async () => {
	const calls: Call[] = [];
	const fetchFn = recordingFetch(async () => stubResponse({ json: { sessions: [], count: 0 } }), calls);
	const client = new DaemonClient({
		baseUrl: "http://127.0.0.1:8787/?token=" + TOKEN + "#frag",
		token: TOKEN,
		fetchFn,
	});
	expect(client.baseUrl).toBe("http://127.0.0.1:8787");
	expect((client as unknown as { token?: unknown }).token).toBeUndefined();
	expect(Object.keys(client)).not.toContain("token");
	expect(JSON.stringify(client)).not.toContain(TOKEN);
	await client.listSessions(1000);
	expect(calls[0].url).toBe("http://127.0.0.1:8787/api/sessions?limit=1000");
	expect(calls[0].url).not.toContain(TOKEN);
	// The credential still reaches the wire as a header, via headers().
	expect(calls[0].headers.Authorization).toBe("Bearer " + TOKEN);
});