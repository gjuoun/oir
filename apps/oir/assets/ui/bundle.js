import * as rt from "nsh:rt";
import { append, bindProp, clone, component, cond, each, element, insert, list, prop, ref, setup, template } from "nsh:rt";
import { UrlScheme, effect, mount, signal, untracked } from "nsh";
import { Button, Dialog, Popover, Sheet } from "nsh/base";

//#region \0nsh-app
(0, rt.target)?.("0.11.1");
setup(null, "{\"cssVars\":{\"theme\":{\"background\":\"#252925\",\"foreground\":\"#e8e9e1\",\"card\":\"#50544f\",\"card-foreground\":\"#e8e9e1\",\"popover\":\"#50544f\",\"popover-foreground\":\"#e8e9e1\",\"primary\":\"#00b0ff\",\"primary-foreground\":\"#252925\",\"secondary\":\"#3e423d\",\"secondary-foreground\":\"#e8e9e1\",\"muted\":\"#3e423d\",\"muted-foreground\":\"#8c8f89\",\"accent\":\"#3e423d\",\"accent-foreground\":\"#e8e9e1\",\"destructive\":\"#fc5d23\",\"border\":\"#3e423d\",\"input\":\"#3e423d\",\"ring\":\"#00b0ff\",\"chart-1\":\"#00b0ff\",\"chart-2\":\"#40c4ff\",\"chart-3\":\"#f3b800\",\"chart-4\":\"#fc5d23\",\"chart-5\":\"#ae81ff\",\"radius\":\"0.625rem\",\"sidebar\":\"#50544f\",\"sidebar-foreground\":\"#e8e9e1\",\"sidebar-primary\":\"#00b0ff\",\"sidebar-primary-foreground\":\"#252925\",\"sidebar-accent\":\"#3e423d\",\"sidebar-accent-foreground\":\"#e8e9e1\",\"sidebar-border\":\"#3e423d\",\"sidebar-ring\":\"#00b0ff\",\"success\":\"#00c853\",\"success-foreground\":\"#252925\",\"warning\":\"#f3b800\",\"warning-foreground\":\"#252925\",\"info\":\"#40c4ff\",\"info-foreground\":\"#252925\",\"surface\":\"#2d312d\",\"surface-foreground\":\"#e8e9e1\",\"selection\":\"#50544f\",\"selection-foreground\":\"#e8e9e1\",\"thinking\":\"#8c8f89\",\"heading\":\"#40c4ff\",\"code\":\"#f3b800\",\"link\":\"#00b0ff\",\"purple\":\"#ae81ff\"}}}", null, null, "{\"id\":\"com.gjuoun.oirpanel\",\"name\":\"oir-panel\",\"version\":\"0.1.0\",\"build\":null,\"development\":true}");

//#endregion
//#region src/lib/errors.ts
function redactToken(token, text) {
	let out = text;
	if (token) out = out.split(token).join("[redacted]");
	out = out.replace(/Bearer\s+[^\s"',;]+/gi, "Bearer [redacted]");
	return out;
}
var DaemonError = class extends Error {
	status;
	kind;
	constructor(status, kind, message) {
		super(message);
		this.name = "DaemonError";
		this.status = status;
		this.kind = kind;
	}
	get unauthorized() {
		return this.status === 401;
	}
};

//#endregion
//#region src/lib/storage.ts
var MemoryStorage = class {
	map = /* @__PURE__ */ new Map();
	getItem(key) {
		return this.map.get(key) ?? null;
	}
	setItem(key, value) {
		this.map.set(key, value);
	}
	removeItem(key) {
		this.map.delete(key);
	}
};
const CONNECTIONS_KEY = "oir.daemons.v1";
function tokenKeyForOrigin(origin) {
	return `oir.daemon.token:${origin}`;
}
/** Browser `localStorage` when present, otherwise an in-memory store. */
function defaultStorage() {
	const ls = globalThis.localStorage;
	if (ls) try {
		ls.getItem("oir.probe");
		return ls;
	} catch {}
	return new MemoryStorage();
}
function loadConnections(storage) {
	try {
		const raw = storage.getItem(CONNECTIONS_KEY);
		if (!raw) return [];
		const parsed = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		const out = [];
		for (const item of parsed) if (item && typeof item === "object") {
			const rec = item;
			if (typeof rec.baseUrl === "string" && rec.baseUrl) out.push({
				baseUrl: rec.baseUrl,
				token: typeof rec.token === "string" ? rec.token : ""
			});
		}
		return out;
	} catch {
		return [];
	}
}
function saveConnections(storage, list) {
	storage.setItem(CONNECTIONS_KEY, JSON.stringify(list));
}
/** Insert or replace one connection, persisting the whole list. */
function upsertConnection(storage, conn) {
	const list = loadConnections(storage).filter((c) => c.baseUrl !== conn.baseUrl);
	list.push(conn);
	saveConnections(storage, list);
	return list;
}
function removeConnection(storage, baseUrl) {
	const list = loadConnections(storage).filter((c) => c.baseUrl !== baseUrl);
	saveConnections(storage, list);
	return list;
}
function getTokenForOrigin(storage, origin) {
	return storage.getItem(tokenKeyForOrigin(origin));
}
function setTokenForOrigin(storage, origin, token) {
	storage.setItem(tokenKeyForOrigin(origin), token);
}
/**
* The token from a URL *fragment* (`#token=…`) only. A `?token=` query
* parameter is deliberately ignored: query strings leak into logs and
* history, fragments do not reach the server.
*/
function parseFragmentToken(input) {
	const hashIdx = input.indexOf("#");
	if (hashIdx < 0) return null;
	const fragment = input.slice(hashIdx + 1);
	if (!fragment) return null;
	const token = new URLSearchParams(fragment).get("token");
	return token ? token : null;
}
/** The same URL with its fragment removed (token stripped after bootstrap). */
function stripFragment(url) {
	const idx = url.indexOf("#");
	return idx >= 0 ? url.slice(0, idx) : url;
}

//#endregion
//#region src/lib/sse.ts
const DEFAULT_BACKOFF = {
	initialMs: 500,
	maxMs: 15e3,
	factor: 2
};
/** Delay for the `attempt`-th consecutive failure (0-based), capped. */
function backoffDelay(attempt, opts) {
	const o = {
		...DEFAULT_BACKOFF,
		...opts
	};
	const delay = o.initialMs * Math.pow(o.factor, Math.max(0, attempt));
	return Math.min(o.maxMs, delay);
}
function defaultSleep(ms) {
	return new Promise((resolve) => setTimeout(resolve, ms));
}
/**
* Incremental SSE frame parser. Feed arbitrary chunks (frames and lines
* may be split across chunks); comment lines such as the `: heartbeat`
* keep-alive are dropped. Frames are emitted on the blank line that
* terminates them, or by `flush()` at end of stream.
*/
var SseParser = class {
	buffer = "";
	push(chunk) {
		let text = this.buffer + chunk;
		let heldCR = "";
		if (text.endsWith("\r")) {
			heldCR = "\r";
			text = text.slice(0, -1);
		}
		text = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
		this.buffer = text + heldCR;
		const frames = [];
		for (;;) {
			const idx = this.buffer.indexOf("\n\n");
			if (idx < 0) break;
			const block = this.buffer.slice(0, idx);
			this.buffer = this.buffer.slice(idx + 2);
			const frame = parseBlock(block);
			if (frame) frames.push(frame);
		}
		return frames;
	}
	flush() {
		const block = this.buffer.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
		this.buffer = "";
		const frame = parseBlock(block);
		return frame ? [frame] : [];
	}
};
function parseBlock(block) {
	let id;
	let event = "message";
	const dataLines = [];
	for (const line of block.split("\n")) {
		if (!line || line.startsWith(":")) continue;
		const colon = line.indexOf(":");
		const field = colon >= 0 ? line.slice(0, colon) : line;
		let value = colon >= 0 ? line.slice(colon + 1) : "";
		if (value.startsWith(" ")) value = value.slice(1);
		if (field === "data") dataLines.push(value);
		else if (field === "event") event = value;
		else if (field === "id" && !value.includes("\0")) id = value;
	}
	if (dataLines.length === 0) return null;
	const frame = {
		event,
		data: dataLines.join("\n")
	};
	if (id !== void 0) frame.id = id;
	return frame;
}
function stripTrailingSlashes(url) {
	return url.replace(/\/+$/, "");
}
/**
* Normalize a hand-entered daemon URL: scheme, no trailing slashes,
* and — critical for token hygiene — no query string or fragment, so a
* baseUrl carrying ?token=… or #… can never put a credential into a
* request/stream URL.
*/
function normalizeBaseUrl(input) {
	let raw = input.trim();
	if (!raw) throw new DaemonError(0, "invalid", "daemon URL is empty");
	if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) raw = `http://${raw}`;
	try {
		const url = new URL(raw);
		if (!url.host) throw new Error("no host");
		url.search = "";
		url.hash = "";
		return stripTrailingSlashes(url.href);
	} catch {
		throw new DaemonError(0, "invalid", "invalid daemon URL");
	}
}
/**
* Build the `/api/stream` URL + resume header.
*
* Global resume: `?since_id=` and the `Last-Event-ID` header (the server
* prefers the header). Per-session resume: `?session_id=&since_seq=`.
* A bare `since_seq` without `session_id` is rejected here so it can
* never reach the wire (the daemon answers it 400).
*/
function buildStreamRequest(baseUrl, resume) {
	const base = stripTrailingSlashes(baseUrl.trim());
	const params = new URLSearchParams();
	const lastEventId = resume?.lastEventId ?? resume?.sinceId;
	if (resume?.sinceSeq !== void 0 && resume.sinceSeq !== null && !resume.sessionId) throw new DaemonError(400, "invalid", "since_seq is a per-session cursor: pass session_id with since_seq, or resume the global stream with since_id");
	if (resume?.sessionId) {
		params.set("session_id", resume.sessionId);
		if (resume.sinceSeq !== void 0 && resume.sinceSeq !== null) params.set("since_seq", String(resume.sinceSeq));
	}
	if (lastEventId !== void 0 && lastEventId !== null && lastEventId !== "") params.set("since_id", String(lastEventId));
	const qs = params.toString();
	const out = { url: `${base}/api/stream${qs ? `?${qs}` : ""}` };
	if (lastEventId !== void 0 && lastEventId !== null && lastEventId !== "") out.lastEventId = String(lastEventId);
	return out;
}
function decodeChunk(chunk, decoder) {
	if (typeof chunk === "string") return chunk;
	if (chunk instanceof Uint8Array) return decoder ? decoder.decode(chunk, { stream: true }) : String.fromCharCode(...chunk);
	if (chunk instanceof ArrayBuffer) return decoder ? decoder.decode(new Uint8Array(chunk), { stream: true }) : "";
	if (ArrayBuffer.isView(chunk)) {
		const bytes = new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
		return decoder ? decoder.decode(bytes, { stream: true }) : "";
	}
	return chunk == null ? "" : String(chunk);
}
function toStreamEvent(frame) {
	let data = frame.data;
	try {
		data = JSON.parse(frame.data);
	} catch {}
	const ev = {
		event: frame.event,
		data,
		raw: frame.data
	};
	if (frame.id !== void 0) {
		ev.id = frame.id;
		const n = Number(frame.id);
		if (Number.isFinite(n)) ev.globalId = n;
	}
	if (data && typeof data === "object") {
		const rec = data;
		if (typeof rec.session_id === "string") ev.sessionId = rec.session_id;
		if (typeof rec.seq === "number") ev.seq = rec.seq;
	}
	return ev;
}
/**
* One daemon SSE connection with automatic reconnect.
*
* `start()` runs until `stop()` (resolving) or a terminal 401 (rejecting
* with a redacted `DaemonError`). Transient failures and stream EOF are
* retried with exponential backoff, resuming from the last global id /
* per-session seq actually received.
*/
/** True when SSE id `a` is greater than `b` (numeric when both parse, else lexical). */
function idGreater(a, b) {
	const an = Number(a);
	const bn = Number(b);
	if (Number.isFinite(an) && Number.isFinite(bn) && a.trim() !== "" && b.trim() !== "") return an > bn;
	return a > b;
}
var StreamConnection = class {
	baseUrl;
	#token;
	fetchFn;
	sleep;
	backoff;
	onEvent;
	onStatus;
	resume;
	stopped = false;
	controller = null;
	running = null;
	lastEventId;
	lastSeqBySession = /* @__PURE__ */ new Map();
	constructor(opts) {
		this.baseUrl = normalizeBaseUrl(opts.baseUrl);
		this.#token = opts.token || void 0;
		this.fetchFn = opts.fetchFn ?? ((url, init) => fetch(url, init));
		this.sleep = opts.sleep ?? defaultSleep;
		this.backoff = opts.backoff;
		this.onEvent = opts.onEvent;
		this.onStatus = opts.onStatus;
		this.resume = { ...opts.resume ?? {} };
		this.lastEventId = opts.resume?.lastEventId != null ? String(opts.resume.lastEventId) : opts.resume?.sinceId != null ? String(opts.resume.sinceId) : void 0;
		if (opts.resume?.sessionId && typeof opts.resume.sinceSeq === "number") this.lastSeqBySession.set(opts.resume.sessionId, opts.resume.sinceSeq);
	}
	get stoppedFlag() {
		return this.stopped;
	}
	seqFor(sessionId) {
		return this.lastSeqBySession.get(sessionId);
	}
	start() {
		if (!this.running) this.running = this.loop();
		return this.running;
	}
	stop() {
		this.stopped = true;
		try {
			this.controller?.abort();
		} catch {}
	}
	currentResume() {
		const resume = { ...this.resume };
		if (this.lastEventId !== void 0) resume.lastEventId = this.lastEventId;
		if (resume.sessionId) {
			const seq = this.lastSeqBySession.get(resume.sessionId);
			if (seq !== void 0) resume.sinceSeq = seq;
		} else delete resume.sinceSeq;
		return resume;
	}
	emit(ev) {
		if (ev.id !== void 0 && (this.lastEventId === void 0 || idGreater(ev.id, this.lastEventId))) this.lastEventId = ev.id;
		if (ev.sessionId && typeof ev.seq === "number") {
			const prev = this.lastSeqBySession.get(ev.sessionId);
			if (prev === void 0 || ev.seq > prev) this.lastSeqBySession.set(ev.sessionId, ev.seq);
		}
		this.onEvent?.(ev);
	}
	async loop() {
		let attempt = 0;
		while (!this.stopped) {
			this.onStatus?.("connecting");
			let failure = null;
			try {
				const { url, lastEventId } = buildStreamRequest(this.baseUrl, this.currentResume());
				const headers = { Accept: "text/event-stream" };
				if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
				if (lastEventId !== void 0) headers["Last-Event-ID"] = lastEventId;
				this.controller = new AbortController();
				const resp = await this.fetchFn(url, {
					headers,
					signal: this.controller.signal
				});
				if (this.stopped) break;
				if (!resp.ok) {
					const body = await resp.text().catch(() => "");
					const msg = redactToken(this.#token, body ? body.slice(0, 200) : resp.statusText ?? "");
					if (resp.status === 401) {
						const err = new DaemonError(401, "unauthorized", `unauthorized (401)${msg ? `: ${msg}` : ""}`);
						this.onStatus?.("error", err.message);
						throw err;
					}
					failure = `stream request failed (${resp.status})${msg ? `: ${msg}` : ""}`;
				} else if (!resp.body) failure = "stream response has no body";
				else {
					this.onStatus?.("connected");
					const parser = new SseParser();
					const decoder = typeof TextDecoder !== "undefined" ? new TextDecoder() : null;
					const reader = resp.body.getReader();
					for (;;) {
						if (this.stopped) break;
						const { done, value } = await reader.read();
						if (done) break;
						for (const frame of parser.push(decodeChunk(value, decoder))) {
							attempt = 0;
							this.emit(toStreamEvent(frame));
						}
					}
					try {
						await reader.cancel?.();
					} catch {}
					if (this.stopped) break;
					failure = "stream ended";
				}
			} catch (e) {
				if (this.stopped) break;
				if (e instanceof DaemonError && e.status === 401) throw e;
				const raw = e instanceof Error ? e.message : String(e);
				if (raw === "AbortError" || e instanceof DOMException && e.name === "AbortError") break;
				failure = redactToken(this.#token, raw) || "stream error";
			}
			if (this.stopped || !failure) break;
			this.onStatus?.("error", failure);
			const delay = backoffDelay(attempt, this.backoff);
			attempt += 1;
			await this.sleep(delay);
		}
	}
};

//#endregion
//#region src/lib/store.ts
var ConnectionStore = class {
	storage;
	fetchFn;
	sleep;
	backoff;
	states = /* @__PURE__ */ new Map();
	streams = /* @__PURE__ */ new Map();
	stateListeners = /* @__PURE__ */ new Set();
	eventListeners = /* @__PURE__ */ new Set();
	constructor(deps = {}) {
		this.storage = deps.storage ?? defaultStorage();
		this.fetchFn = deps.fetchFn;
		this.sleep = deps.sleep;
		this.backoff = deps.backoff;
		for (const conn of loadConnections(this.storage)) this.states.set(conn.baseUrl, {
			baseUrl: conn.baseUrl,
			status: "disconnected"
		});
	}
	getSnapshot() {
		return [...this.states.values()].map((s) => ({ ...s }));
	}
	subscribe(listener) {
		this.stateListeners.add(listener);
		return () => this.stateListeners.delete(listener);
	}
	onEvent(listener) {
		this.eventListeners.add(listener);
		return () => this.eventListeners.delete(listener);
	}
	listConnections() {
		return loadConnections(this.storage);
	}
	setState(baseUrl, patch) {
		const next = {
			...this.states.get(baseUrl) ?? {
				baseUrl,
				status: "disconnected"
			},
			...patch,
			baseUrl
		};
		if (next.status !== "error") delete next.error;
		this.states.set(baseUrl, next);
		for (const fn of this.stateListeners) fn(this.getSnapshot());
	}
	/** Persist a manually entered daemon (URL + token) and register it. */
	addConnection(baseUrl, token) {
		const normalized = normalizeBaseUrl(baseUrl);
		upsertConnection(this.storage, {
			baseUrl: normalized,
			token: token ?? ""
		});
		this.setState(normalized, { status: this.states.get(normalized)?.status ?? "disconnected" });
		return this.states.get(normalized);
	}
	removeConnection(baseUrl) {
		const normalized = stripSafe(baseUrl);
		this.disconnect(normalized);
		removeConnection(this.storage, normalized);
		this.states.delete(normalized);
		for (const fn of this.stateListeners) fn(this.getSnapshot());
	}
	/**
	* Fragment bootstrap, then same-origin self-connect from whatever
	* token is stored for this origin. No-op outside a browser location.
	*/
	bootstrap(location) {
		const loc = location ?? browserLocation();
		if (!loc) return this.getSnapshot();
		const bootstrapped = bootstrapFromFragment(loc, this.storage);
		if (bootstrapped) this.states.set(bootstrapped.baseUrl, {
			baseUrl: bootstrapped.baseUrl,
			status: "disconnected"
		});
		const self = sameOriginConnection(loc, this.storage);
		if (bootstrapped || self.token) this.addConnection(self.baseUrl, self.token || bootstrapped?.token || "");
		else if (!this.states.has(self.baseUrl)) this.states.set(self.baseUrl, {
			baseUrl: self.baseUrl,
			status: "disconnected"
		});
		for (const fn of this.stateListeners) fn(this.getSnapshot());
		return this.getSnapshot();
	}
	/** Start (or restart) the SSE stream for one persisted connection. */
	connect(baseUrl, resume) {
		const normalized = normalizeBaseUrl(baseUrl);
		const conn = loadConnections(this.storage).find((c) => c.baseUrl === normalized) ?? {
			baseUrl: normalized,
			token: ""
		};
		this.disconnect(normalized);
		const token = conn.token || void 0;
		const stream = new StreamConnection({
			baseUrl: normalized,
			token,
			fetchFn: this.fetchFn,
			sleep: this.sleep,
			backoff: this.backoff,
			resume,
			onStatus: (status, error) => {
				if (status === "error") this.setState(normalized, {
					status: "error",
					error: redactToken(token, error ?? "stream error")
				});
				else this.setState(normalized, { status });
			},
			onEvent: (event) => {
				if (event.id !== void 0) this.setState(normalized, {
					status: "connected",
					lastEventId: event.id
				});
				for (const fn of this.eventListeners) fn(normalized, event);
			}
		});
		this.streams.set(normalized, stream);
		stream.start().catch((e) => {
			const raw = e instanceof Error ? e.message : String(e);
			this.setState(normalized, {
				status: "error",
				error: redactToken(token, raw)
			});
		});
		return stream;
	}
	connectStored(resume) {
		return this.listConnections().map((c) => this.connect(c.baseUrl, resume));
	}
	disconnect(baseUrl) {
		const normalized = stripSafe(baseUrl);
		const stream = this.streams.get(normalized);
		if (stream) {
			stream.stop();
			this.streams.delete(normalized);
		}
		if (this.states.has(normalized)) this.setState(normalized, { status: "disconnected" });
	}
	/** A REST client for one connection (token kept inside the client). */
	clientFor(baseUrl) {
		const normalized = normalizeBaseUrl(baseUrl);
		const conn = loadConnections(this.storage).find((c) => c.baseUrl === normalized);
		return new DaemonClient({
			baseUrl: normalized,
			token: conn?.token || void 0,
			fetchFn: this.fetchFn
		});
	}
};
function stripSafe(url) {
	try {
		return normalizeBaseUrl(url);
	} catch {
		return url.replace(/\/+$/, "");
	}
}

//#endregion
//#region src/lib/detail.ts
function formatTokenCount(n) {
	const v = Number.isFinite(n) ? Math.trunc(n) : 0;
	const sign = v < 0 ? "-" : "";
	const digits = String(Math.abs(v));
	let out = "";
	for (let i = 0; i < digits.length; i++) {
		if (i > 0 && (digits.length - i) % 3 === 0) out += ",";
		out += digits[i];
	}
	return sign + out;
}
function formatCostMicroDisplay(micro) {
	const v = Number.isFinite(micro) ? Math.trunc(micro) : 0;
	const sign = v < 0 ? "-" : "";
	const abs = Math.abs(v);
	const dollars = Math.floor(abs / 1e6);
	const frac = String(abs % 1e6).padStart(6, "0");
	return `${sign}$${formatTokenCount(dollars)}.${frac}`;
}
function asRecord(v) {
	return v !== null && typeof v === "object" && !Array.isArray(v) ? v : null;
}
function stringField(obj, keys) {
	if (!obj) return void 0;
	for (const k of keys) {
		const v = obj[k];
		if (typeof v === "string") return v;
		if (typeof v === "number" && Number.isFinite(v)) return String(v);
	}
}
function extractPayloadText(payload) {
	if (typeof payload === "string") return payload;
	const obj = asRecord(payload);
	const t = stringField(obj, ["content", "text"]);
	if (t !== void 0) return t;
	if (obj || Array.isArray(payload)) try {
		return JSON.stringify(payload) ?? "";
	} catch {
		return "";
	}
	if (payload === null || payload === void 0) return "";
	return String(payload);
}
function valueToText(v) {
	if (typeof v === "string") return v;
	if (v === null || v === void 0) return "";
	try {
		return JSON.stringify(v) ?? String(v);
	} catch {
		return String(v);
	}
}
function toolCallIdFor(payload, sessionId, seq) {
	const fromPayload = stringField(asRecord(payload), [
		"tool_call_id",
		"tool_use_id",
		"toolCallId",
		"id"
	]);
	if (fromPayload !== void 0 && fromPayload !== "") return fromPayload;
	return `${sessionId}:${seq}`;
}
function toolCallNameFor(payload) {
	return stringField(asRecord(payload), [
		"name",
		"tool_name",
		"tool"
	]) || "tool";
}
const SSE_TYPES = /* @__PURE__ */ new Set([
	"TEXT_MESSAGE_CONTENT",
	"TOOL_CALL_START",
	"TOOL_CALL_ARGS",
	"TOOL_CALL_RESULT",
	"RUN_STARTED",
	"RUN_FINISHED",
	"CUSTOM"
]);
function restCategory(kind) {
	switch (kind) {
		case "user":
		case "assistant": return "text";
		case "tool_use":
		case "tool_call": return "tool_call_start";
		case "tool_call_args":
		case "tool_call_update": return "tool_call_args";
		case "tool_result": return "tool_call_result";
		case "turn_start":
		case "run_started": return "run_started";
		case "turn_end":
		case "run_finished": return "run_finished";
		default: return null;
	}
}
function normalizeRestEvent(ev) {
	const kind = ev.kind ?? "";
	const payload = ev.payload;
	const obj = asRecord(payload);
	const sessionId = ev.session_id ?? "";
	const seq = ev.seq ?? 0;
	const messageId = `${sessionId}:${seq}`;
	const base = {
		category: "custom",
		seq,
		sessionId,
		tsNs: ev.ts_ns ?? 0,
		kind,
		type: "",
		messageId,
		payload
	};
	const cat = restCategory(kind);
	if (cat === "text") return {
		...base,
		category: "text",
		role: kind,
		text: extractPayloadText(payload)
	};
	if (cat === "tool_call_start") return {
		...base,
		category: cat,
		toolCallId: toolCallIdFor(payload, sessionId, seq),
		toolCallName: toolCallNameFor(payload)
	};
	if (cat === "tool_call_args") {
		const delta = stringField(obj, ["delta", "args"]) ?? (typeof obj?.input !== "undefined" ? valueToText(obj.input) : void 0) ?? extractPayloadText(payload);
		return {
			...base,
			category: cat,
			toolCallId: toolCallIdFor(payload, sessionId, seq),
			delta
		};
	}
	if (cat === "tool_call_result") {
		const content = stringField(obj, [
			"content",
			"text",
			"result",
			"output"
		]) ?? extractPayloadText(payload);
		return {
			...base,
			category: cat,
			toolCallId: toolCallIdFor(payload, sessionId, seq),
			toolCallName: toolCallNameFor(payload),
			content,
			role: "tool"
		};
	}
	if (cat === "run_started" || cat === "run_finished") {
		const runId = stringField(obj, [
			"runId",
			"run_id",
			"id"
		]) ?? messageId;
		return {
			...base,
			category: cat,
			runId
		};
	}
	return {
		...base,
		category: "custom",
		customName: kind,
		customValue: payload
	};
}
function normalizeStreamEvent(data, meta) {
	const obj = asRecord(data);
	const type = (obj && typeof obj.type === "string" ? obj.type : void 0) ?? (meta?.eventName && SSE_TYPES.has(meta.eventName) ? meta.eventName : void 0);
	const seq = typeof obj?.seq === "number" ? obj.seq : meta?.seq ?? 0;
	const sessionId = (typeof obj?.session_id === "string" ? obj.session_id : void 0) ?? (typeof obj?.threadId === "string" ? obj.threadId : void 0) ?? meta?.sessionId ?? "";
	const tsNs = typeof obj?.ts_ns === "number" ? obj.ts_ns : 0;
	const kind = typeof obj?.kind === "string" ? obj.kind : "";
	const payload = obj && "payload" in obj ? obj.payload : data;
	const messageId = typeof obj?.messageId === "string" ? obj.messageId : `${sessionId}:${seq}`;
	const base = {
		category: "custom",
		seq,
		sessionId,
		tsNs,
		kind,
		type: type ?? "",
		messageId,
		payload
	};
	if (type !== void 0 && SSE_TYPES.has(type)) switch (type) {
		case "TEXT_MESSAGE_CONTENT": {
			const role = typeof obj?.role === "string" ? obj.role : "assistant";
			const text = stringField(obj, [
				"contentDelta",
				"content",
				"text"
			]) ?? extractPayloadText(payload);
			return {
				...base,
				category: "text",
				role,
				text
			};
		}
		case "TOOL_CALL_START": return {
			...base,
			category: "tool_call_start",
			toolCallId: stringField(obj, [
				"toolCallId",
				"tool_call_id",
				"tool_use_id"
			]) ?? toolCallIdFor(payload, sessionId, seq),
			toolCallName: stringField(obj, [
				"toolCallName",
				"name",
				"tool_name",
				"tool"
			]) ?? "tool"
		};
		case "TOOL_CALL_ARGS": return {
			...base,
			category: "tool_call_args",
			toolCallId: stringField(obj, [
				"toolCallId",
				"tool_call_id",
				"tool_use_id"
			]) ?? toolCallIdFor(payload, sessionId, seq),
			delta: stringField(obj, ["delta"]) ?? extractPayloadText(payload)
		};
		case "TOOL_CALL_RESULT": {
			const content = stringField(obj, [
				"content",
				"result",
				"output"
			]) ?? (obj && "content" in obj ? valueToText(obj.content) : extractPayloadText(payload));
			return {
				...base,
				category: "tool_call_result",
				toolCallId: stringField(obj, [
					"toolCallId",
					"tool_call_id",
					"tool_use_id"
				]) ?? toolCallIdFor(payload, sessionId, seq),
				toolCallName: stringField(obj, [
					"toolCallName",
					"name",
					"tool_name",
					"tool"
				]) ?? toolCallNameFor(payload),
				content,
				role: "tool"
			};
		}
		case "RUN_STARTED":
		case "RUN_FINISHED": return {
			...base,
			category: type === "RUN_STARTED" ? "run_started" : "run_finished",
			runId: stringField(obj, ["runId", "run_id"]) ?? messageId
		};
		case "CUSTOM": return {
			...base,
			category: "custom",
			customName: typeof obj?.name === "string" ? obj.name : kind || "CUSTOM",
			customValue: obj && "value" in obj ? obj.value : payload
		};
	}
	if (kind && restCategory(kind)) return normalizeRestEvent({
		id: typeof obj?.id === "number" ? obj.id : 0,
		parent_id: typeof obj?.parent_id === "number" ? obj.parent_id : null,
		session_id: sessionId,
		seq,
		depth: typeof obj?.depth === "number" ? obj.depth : 0,
		ts_ns: tsNs,
		kind,
		job_status: typeof obj?.job_status === "string" ? obj.job_status : null,
		job_ref: typeof obj?.job_ref === "string" ? obj.job_ref : null,
		tokens_in: 0,
		tokens_out: 0,
		cost_micro: 0,
		tainted: false,
		payload
	});
	if (type !== void 0) return {
		...base,
		category: "custom",
		customName: type,
		customValue: obj && "value" in obj ? obj.value : data
	};
	return null;
}
function normalizeAnyEvent(raw) {
	if (raw === null || typeof raw !== "object") return null;
	const rec = raw;
	if ("data" in rec && "event" in rec && !("payload" in rec) && !("kind" in rec)) return normalizeStreamEvent(rec.data, {
		seq: typeof rec.seq === "number" ? rec.seq : void 0,
		sessionId: typeof rec.sessionId === "string" ? rec.sessionId : void 0,
		eventName: typeof rec.event === "string" ? rec.event : void 0
	});
	if (typeof rec.kind === "string" && "seq" in rec && "payload" in rec) return normalizeRestEvent(raw);
	return normalizeStreamEvent(raw, {
		seq: typeof rec.seq === "number" ? rec.seq : void 0,
		sessionId: typeof rec.session_id === "string" ? rec.session_id : void 0
	});
}
function normalizeStreamFrame(ev) {
	return normalizeStreamEvent(ev.data, {
		seq: ev.seq,
		sessionId: ev.sessionId,
		eventName: ev.event
	});
}
function dedupeAndSortBySeq(events) {
	const seen = /* @__PURE__ */ new Set();
	const out = [];
	const unsequenced = [];
	for (const e of events) if (e.seq > 0) {
		if (seen.has(e.seq)) continue;
		seen.add(e.seq);
		out.push(e);
	} else unsequenced.push(e);
	out.sort((a, b) => a.seq - b.seq);
	return [...out, ...unsequenced];
}
function mergeBySeq(existing, incoming) {
	return dedupeAndSortBySeq([...existing, ...incoming]);
}
function maxSeqOf(events, fallback = 0) {
	let m = fallback;
	for (const e of events) if (e.seq > m) m = e.seq;
	return m;
}
const HISTORY_PAGE_LIMIT = 1e3;
async function fetchAllHistory(fetchPage, opts) {
	const limit = Math.min(1e3, Math.max(1, Math.trunc(opts?.limit ?? 1e3) || 1));
	const maxPages = opts?.maxPages ?? 1e4;
	let since = opts?.sinceSeq ?? 0;
	const all = [];
	let pages = 0;
	for (;;) {
		if (pages >= maxPages) throw new Error(`history paging exceeded ${maxPages} pages at since_seq=${since} (refusing to truncate)`);
		const page = await fetchPage(since, limit);
		pages++;
		for (const e of page.events ?? []) all.push(e);
		if (!page.has_more) {
			const events = dedupeAndSortBySeq(all);
			return {
				events,
				nextSinceSeq: Math.max(page.next_since_seq ?? since, maxSeqOf(events, since)),
				pages
			};
		}
		const next = page.next_since_seq;
		if (typeof next !== "number" || !Number.isFinite(next) || next <= since) throw new Error(`history paging stalled: has_more=true but next_since_seq=${String(next)} <= since_seq=${since} (refusing to truncate)`);
		since = next;
	}
}
function buildRenderBlocks(events) {
	const sorted = dedupeAndSortBySeq(events);
	const blocks = [];
	const toolById = /* @__PURE__ */ new Map();
	const textByMessage = /* @__PURE__ */ new Map();
	for (const ev of sorted) switch (ev.category) {
		case "text": {
			const key = ev.messageId ?? `${ev.sessionId}:${ev.seq}`;
			const existing = textByMessage.get(key);
			if (existing && existing.role === (ev.role ?? "assistant")) {
				existing.text += ev.text ?? "";
				existing.seqs.push(ev.seq);
			} else {
				const block = {
					type: "text",
					role: ev.role ?? "assistant",
					text: ev.text ?? "",
					seq: ev.seq,
					seqs: [ev.seq]
				};
				blocks.push(block);
				textByMessage.set(key, block);
			}
			break;
		}
		case "tool_call_start": {
			const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
			let block = toolById.get(id);
			if (!block) {
				block = {
					type: "tool_call",
					toolCallId: id,
					name: ev.toolCallName ?? "tool",
					args: "",
					startSeq: ev.seq,
					seqs: [ev.seq],
					complete: false,
					unpaired: false
				};
				toolById.set(id, block);
				blocks.push(block);
			} else {
				block.seqs.push(ev.seq);
				if (ev.toolCallName && ev.toolCallName !== "tool") block.name = ev.toolCallName;
			}
			break;
		}
		case "tool_call_args": {
			const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
			let block = toolById.get(id);
			if (!block) {
				block = {
					type: "tool_call",
					toolCallId: id,
					name: "tool",
					args: "",
					startSeq: ev.seq,
					seqs: [],
					complete: false,
					unpaired: true
				};
				toolById.set(id, block);
				blocks.push(block);
			}
			block.args += ev.delta ?? "";
			block.seqs.push(ev.seq);
			break;
		}
		case "tool_call_result": {
			const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
			let block = toolById.get(id);
			if (!block) {
				block = {
					type: "tool_call",
					toolCallId: id,
					name: ev.toolCallName ?? "tool",
					args: "",
					result: ev.content ?? "",
					startSeq: ev.seq,
					seqs: [ev.seq],
					complete: true,
					unpaired: true
				};
				toolById.set(id, block);
				blocks.push(block);
			} else {
				if (ev.toolCallName && ev.toolCallName !== "tool") block.name = ev.toolCallName;
				block.result = ev.content ?? "";
				block.complete = true;
				block.seqs.push(ev.seq);
			}
			break;
		}
		case "run_started":
		case "run_finished":
			blocks.push({
				type: ev.category,
				runId: ev.runId ?? `${ev.sessionId}:${ev.seq}`,
				seq: ev.seq
			});
			break;
		case "custom": blocks.push({
			type: "custom",
			name: ev.customName ?? ev.kind ?? "CUSTOM",
			value: ev.customValue,
			seq: ev.seq
		});
	}
	return blocks;
}
function flattenJobTree(tree) {
	const out = [];
	const visit = (node, depth) => {
		const sessionId = node.session?.id ?? node.job?.session_id ?? "";
		const title = node.session?.title || node.session?.name || node.job?.name || sessionId || "(no session)";
		out.push({
			node,
			depth,
			sessionId,
			title,
			status: node.job?.status || "unknown",
			job: node.job,
			session: node.session ?? null
		});
		for (const child of node.children ?? []) visit(child, depth + 1);
	};
	for (const top of tree ?? []) visit(top, 0);
	return out;
}
function jobTreeRows(payload) {
	return flattenJobTree(payload?.tree ?? []);
}
async function loadSessionDetail(client, sessionId, opts) {
	const [summary, history, jobsResult] = await Promise.all([
		client.getSession(sessionId),
		fetchAllHistory((sinceSeq, limit) => client.getSessionEvents(sessionId, {
			sinceSeq,
			limit
		}), { limit: opts?.limit }),
		client.getSessionJobs(sessionId).then((jobs) => ({
			jobs,
			error: void 0
		}), (e) => ({
			jobs: null,
			error: redactToken(void 0, e instanceof Error ? e.message : String(e)) || "jobs unavailable"
		}))
	]);
	const normalized = history.events.map(normalizeRestEvent);
	return {
		summary,
		history: history.events,
		normalized,
		blocks: buildRenderBlocks(normalized),
		jobs: jobsResult.jobs,
		...jobsResult.error ? { jobsError: jobsResult.error } : {},
		nextSinceSeq: history.nextSinceSeq
	};
}
var SessionEventFeed = class {
	events;
	cursor;
	constructor(history, historyCursor = 0) {
		this.events = dedupeAndSortBySeq(history);
		this.cursor = Math.max(historyCursor, maxSeqOf(this.events, historyCursor));
	}
	addLive(ev) {
		if (!ev) return false;
		const before = this.events.length;
		this.events = mergeBySeq(this.events, [ev]);
		if (ev.seq > this.cursor) this.cursor = ev.seq;
		return this.events.length !== before || ev.seq > 0;
	}
	addLiveRaw(raw) {
		return this.addLive(normalizeAnyEvent(raw));
	}
	addLiveFrame(frame) {
		return this.addLive(normalizeStreamFrame(frame));
	}
	getEvents() {
		return this.events;
	}
	getBlocks() {
		return buildRenderBlocks(this.events);
	}
	resumeSeq() {
		return this.cursor;
	}
};

//#endregion
//#region src/lib/client.ts
function originOf(url) {
	try {
		return new URL(url).origin;
	} catch {
		return stripTrailingSlashes(url);
	}
}
var DaemonClient = class {
	baseUrl;
	#token;
	fetchFn;
	constructor(opts) {
		this.baseUrl = normalizeBaseUrl(opts.baseUrl);
		this.#token = opts.token || void 0;
		this.fetchFn = opts.fetchFn ?? ((url, init) => fetch(url, init));
	}
	headers() {
		const headers = { Accept: "application/json" };
		if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
		return headers;
	}
	async requestJson(path) {
		const url = `${this.baseUrl}${path}`;
		let resp;
		try {
			resp = await this.fetchFn(url, {
				method: "GET",
				headers: this.headers()
			});
		} catch (e) {
			const raw = e instanceof Error ? e.message : String(e);
			throw new DaemonError(0, "network", redactToken(this.#token, `network error: ${raw}`));
		}
		if (!resp.ok) {
			const body = await resp.text().catch(() => "");
			const msg = redactToken(this.#token, body ? body.slice(0, 200) : resp.statusText ?? "");
			if (resp.status === 401) throw new DaemonError(401, "unauthorized", `unauthorized (401)${msg ? `: ${msg}` : ""}`);
			throw new DaemonError(resp.status, "http", `request failed (${resp.status})${msg ? `: ${msg}` : ""}`);
		}
		try {
			return await resp.json();
		} catch {
			return JSON.parse(await resp.text());
		}
	}
	async listSessions(limit) {
		const qs = limit !== void 0 ? `?limit=${encodeURIComponent(String(limit))}` : "";
		return await this.requestJson(`/api/sessions${qs}`);
	}
	async getSession(id) {
		return await this.requestJson(`/api/sessions/${encodeURIComponent(id)}`);
	}
	async getSessionEvents(id, opts) {
		const params = new URLSearchParams();
		if (opts?.sinceSeq !== void 0) params.set("since_seq", String(opts.sinceSeq));
		if (opts?.limit !== void 0) params.set("limit", String(opts.limit));
		const qs = params.toString();
		return await this.requestJson(`/api/sessions/${encodeURIComponent(id)}/events${qs ? `?${qs}` : ""}`);
	}
	async getSessionJobs(id) {
		return await this.requestJson(`/api/sessions/${encodeURIComponent(id)}/jobs`);
	}
	/** Open the SSE stream for this daemon (fetch streaming, see sse.ts). */
	stream(opts) {
		return new StreamConnection({
			...opts,
			baseUrl: this.baseUrl,
			token: this.#token,
			fetchFn: this.fetchFn
		});
	}
};
/**
* Fragment bootstrap: read `#token=…`, store it against the page origin
* (the daemon origin when `oir ui` opens `/#token=`, and register the
* connection for persistence), then strip the fragment via replaceState
* so the token never sits in the address bar or history. A `?token=`
* query parameter is ignored by design. Returns null when there is no
* fragment token.
*/
function bootstrapFromFragment(location, storage = defaultStorage()) {
	const token = parseFragmentToken(location.href);
	if (!token) return null;
	const origin = location.origin ?? originOf(location.href);
	setTokenForOrigin(storage, origin, token);
	upsertConnection(storage, {
		baseUrl: origin,
		token
	});
	const cleanedUrl = stripFragment(location.href);
	location.replaceState?.(cleanedUrl);
	return {
		token,
		origin,
		baseUrl: origin,
		cleanedUrl
	};
}
/**
* The browser's current location, when running in one. The NSH web
* runtime has no real `location`/`history` globals (it can surface a
* bogus href/origin such as `"null"`), so reject anything that is not
* an absolute http(s) URL with a real origin instead of letting it
* poison the connection list. App code should prefer `UrlScheme`.
*/
function browserLocation() {
	const g = globalThis;
	const href = g.location?.href;
	if (!href || !/^https?:\/\//i.test(href)) return null;
	const origin = originOf(href);
	if (!origin || origin === "null") return null;
	return {
		href,
		origin: g.location?.origin && g.location.origin !== "null" ? g.location.origin : origin,
		replaceState: (url) => g.history?.replaceState?.(null, "", url)
	};
}
/**
* Same-origin self-connection: the persisted token for this origin, if
* any. Manual multi-daemon entries live in the connection list instead.
*/
function sameOriginConnection(location, storage = defaultStorage()) {
	const origin = location.origin ?? originOf(location.href);
	return {
		baseUrl: origin,
		token: getTokenForOrigin(storage, origin) ?? ""
	};
}

//#endregion
//#region src/lib/sessions.ts
const ROOT_SESSION_LIMIT = 1e3;
/**
* Display status for one session. The job's status (job_status
* semantics) is authoritative when present; otherwise the display
* status is the derived placeholder "unknown".
*/
function deriveSessionStatus(job) {
	if (job && typeof job.status === "string" && job.status !== "") return {
		status: job.status,
		derived: false,
		source: "job"
	};
	return {
		status: "unknown",
		derived: true,
		source: "none"
	};
}
/** host[:port] of a daemon base URL, used as the human source label. */
function daemonLabelFor(baseUrl) {
	const raw = (baseUrl ?? "").trim().replace(/\/+$/, "");
	if (!raw) return "daemon";
	try {
		return new URL(raw).host || raw;
	} catch {
		return raw;
	}
}
function isTruncatedAtLimit(count, limit = ROOT_SESSION_LIMIT) {
	return count >= limit;
}
function truncationNotice(count, daemonLabel, limit = ROOT_SESSION_LIMIT) {
	if (!isTruncatedAtLimit(count, limit)) return null;
	return `Showing first ${limit} roots${daemonLabel ? ` from ${daemonLabel}` : ""} — more roots may exist (truncated at limit=${limit}).`;
}
function nodeTitle(session, job, sessionId) {
	if (session?.title) return session.title;
	if (session?.name) return session.name;
	if (job?.name) return job.name;
	return sessionId || "(no session)";
}
function makeNode(session, job, depth) {
	const sessionId = session?.id ?? job?.session_id ?? job?.root_session ?? "";
	const derived = deriveSessionStatus(job);
	return {
		sessionId,
		session,
		job,
		title: nodeTitle(session, job, sessionId),
		status: derived.status,
		statusDerived: derived.derived,
		statusSource: derived.source,
		depth,
		children: [],
		descendantCount: 0,
		directChildCount: 0,
		tokensIn: session?.tokens_in_total ?? 0,
		tokensOut: session?.tokens_out_total ?? 0,
		costMicro: session?.cost_micro_total ?? 0,
		subtreeTokensIn: 0,
		subtreeTokensOut: 0,
		subtreeCostMicro: 0
	};
}
/** Post-order fill: descendant counts and subtree token/cost sums (own + all descendants). Cycle-guarded: a back-edge to an ancestor on the current path is skipped (not counted), so a cyclic tree cannot overflow the stack. */
function finalize(node, path = /* @__PURE__ */ new Set()) {
	if (path.has(node)) return node;
	path.add(node);
	let descendants = 0;
	let tIn = node.tokensIn;
	let tOut = node.tokensOut;
	let cost = node.costMicro;
	let counted = 0;
	for (const child of node.children ?? []) {
		if (path.has(child)) continue;
		finalize(child, path);
		counted++;
		descendants += 1 + child.descendantCount;
		tIn += child.subtreeTokensIn;
		tOut += child.subtreeTokensOut;
		cost += child.subtreeCostMicro;
	}
	path.delete(node);
	node.directChildCount = counted;
	node.descendantCount = descendants;
	node.subtreeTokensIn = tIn;
	node.subtreeTokensOut = tOut;
	node.subtreeCostMicro = cost;
	return node;
}
function fromTreeNode(treeNode, depth, path = /* @__PURE__ */ new Set()) {
	const node = makeNode(treeNode.session ?? null, treeNode.job ?? null, depth);
	if (path.has(treeNode)) return node;
	path.add(treeNode);
	node.children = (treeNode.children ?? []).map((c) => fromTreeNode(c, depth + 1, path));
	path.delete(treeNode);
	return node;
}
/**
* Fallback tree from flat sessions/jobs parent links, used when the
* payload's `tree` field is empty. Roots are sessions with an empty
* parent_session; sessions whose parent is absent from the payload
* become top-level orphans (still visible, never silently dropped),
* and jobs without a matching session still get a node.
*/
function buildFromFlatLinks(payload, fallbackRoot) {
	const sessions = [];
	const seen = /* @__PURE__ */ new Set();
	const addSession = (s) => {
		if (s && s.id && !seen.has(s.id)) {
			seen.add(s.id);
			sessions.push(s);
		}
	};
	addSession(payload.root ?? fallbackRoot ?? null);
	for (const s of payload.sessions ?? []) addSession(s);
	addSession(fallbackRoot ?? null);
	const jobBySession = /* @__PURE__ */ new Map();
	for (const job of payload.jobs ?? []) if (job.session_id && !jobBySession.has(job.session_id)) jobBySession.set(job.session_id, job);
	const nodes = /* @__PURE__ */ new Map();
	for (const s of sessions) nodes.set(s.id, makeNode(s, jobBySession.get(s.id) ?? null, 0));
	for (const job of payload.jobs ?? []) {
		const sid = job.session_id;
		if (sid && !nodes.has(sid)) nodes.set(sid, makeNode(null, job, 0));
	}
	const tops = [];
	const parentOf = (node) => {
		if (node.session) return node.session.parent_session ?? "";
		return node.job?.parent_session ?? "";
	};
	const wouldCycle = (node, parent) => {
		const guard = /* @__PURE__ */ new Set();
		let cur = parent;
		while (cur && !guard.has(cur)) {
			if (cur === node) return true;
			guard.add(cur);
			const pid = parentOf(cur);
			cur = pid ? nodes.get(pid) : void 0;
		}
		return false;
	};
	for (const node of nodes.values()) {
		const parentId = parentOf(node);
		const parent = parentId ? nodes.get(parentId) : void 0;
		if (parent && parent !== node && !wouldCycle(node, parent)) parent.children.push(node);
		else tops.push(node);
	}
	const setDepth = (n, d, seen = /* @__PURE__ */ new Set()) => {
		if (seen.has(n)) return;
		seen.add(n);
		n.depth = d;
		for (const c of n.children ?? []) setDepth(c, d + 1, seen);
	};
	for (const t of tops) setDepth(t, 0);
	const reachable = /* @__PURE__ */ new Set();
	const mark = (n) => {
		if (reachable.has(n)) return;
		reachable.add(n);
		for (const c of n.children) mark(c);
	};
	for (const t of tops) mark(t);
	for (const n of nodes.values()) if (!reachable.has(n)) {
		n.children = n.children.filter((c) => c !== n);
		setDepth(n, 0);
		tops.push(n);
		mark(n);
	}
	return tops;
}
/**
* Build the swarm tree(s) for one root payload. The payload's `tree`
* field is preferred; when empty, the tree is rebuilt from the flat
* sessions/jobs parent links.
*/
function buildSwarmTree(payload, fallbackRoot) {
	if (payload.tree && payload.tree.length > 0) return payload.tree.map((t) => finalize(fromTreeNode(t, 0)));
	return buildFromFlatLinks(payload, fallbackRoot).map((n) => finalize(n));
}
/** Summarize one root's swarm: root node plus descendant/token/cost aggregates. */
function summarizeSwarm(payload, fallbackRoot) {
	const tops = buildSwarmTree(payload, fallbackRoot);
	if (tops.length === 0) return null;
	const rootId = payload.root_session || "";
	const rootNode = tops.find((t) => t.sessionId === rootId) ?? tops.find((t) => t.session?.id === rootId) ?? tops[0];
	return {
		rootId: rootNode.sessionId || rootId,
		rootNode,
		extraTops: tops.filter((t) => t !== rootNode),
		descendantCount: rootNode.descendantCount,
		subtreeTokensIn: rootNode.subtreeTokensIn,
		subtreeTokensOut: rootNode.subtreeTokensOut,
		subtreeCostMicro: rootNode.subtreeCostMicro
	};
}
function errorMessage(e) {
	const raw = e instanceof Error ? e.message : String(e);
	return redactToken(void 0, raw) || "unknown error";
}
/** Pure multi-daemon merge of root sessions + their per-root jobs payloads. */
function mergeDaemonRoots(inputs) {
	const rows = [];
	const truncations = [];
	const daemonLabels = [];
	for (const input of inputs) {
		const label = input.label ?? daemonLabelFor(input.baseUrl);
		daemonLabels.push(label);
		const notice = truncationNotice(input.sessions.length, label);
		if (notice) truncations.push({
			daemonLabel: label,
			daemonBaseUrl: input.baseUrl,
			count: input.sessions.length,
			notice
		});
		for (const session of input.sessions) {
			const payload = input.jobsByRootId?.[session.id] ?? null;
			const jobsError = input.jobsErrorsByRootId?.[session.id];
			const swarm = payload ? summarizeSwarm(payload, session) : null;
			const rootMatches = swarm !== null && swarm.rootNode.sessionId === session.id;
			let derived;
			if (rootMatches && swarm) derived = {
				status: swarm.rootNode.status,
				derived: swarm.rootNode.statusDerived,
				source: swarm.rootNode.statusSource
			};
			else if (payload) derived = deriveSessionStatus((payload.jobs ?? []).find((j) => j.session_id === session.id) ?? null);
			else derived = deriveSessionStatus(null);
			rows.push({
				session,
				daemonLabel: label,
				daemonBaseUrl: input.baseUrl,
				status: derived.status,
				statusDerived: derived.derived,
				statusSource: derived.source,
				descendantCount: swarm && rootMatches ? swarm.descendantCount : null,
				directChildCount: swarm && rootMatches ? swarm.rootNode.directChildCount : null,
				tokensIn: session.tokens_in_total ?? 0,
				tokensOut: session.tokens_out_total ?? 0,
				costMicro: session.cost_micro_total ?? 0,
				subtreeTokensIn: rootMatches && swarm ? swarm.subtreeTokensIn : null,
				subtreeTokensOut: rootMatches && swarm ? swarm.subtreeTokensOut : null,
				subtreeCostMicro: rootMatches && swarm ? swarm.subtreeCostMicro : null,
				swarm,
				...jobsError ? { jobsError } : {}
			});
		}
	}
	rows.sort((a, b) => {
		if (b.session.updated_ns !== a.session.updated_ns) return b.session.updated_ns - a.session.updated_ns;
		if (a.daemonLabel !== b.daemonLabel) return a.daemonLabel < b.daemonLabel ? -1 : 1;
		return a.session.id < b.session.id ? -1 : a.session.id > b.session.id ? 1 : 0;
	});
	return {
		rows,
		errors: [],
		truncations,
		daemonLabels
	};
}
/**
* Fetch root sessions (explicit limit=1000) plus, per root, that
* root's /jobs payload from every given daemon. Per-daemon and
* per-root failures are collected in `errors` (and `row.jobsError`)
* instead of failing the whole aggregation.
*/
async function loadAggregatedSessions(clients, limit = ROOT_SESSION_LIMIT) {
	const errors = [];
	const merged = mergeDaemonRoots(await Promise.all(clients.map(async (client) => {
		const label = daemonLabelFor(client.baseUrl);
		let sessions = [];
		try {
			sessions = (await client.listSessions(limit)).sessions ?? [];
		} catch (e) {
			errors.push({
				daemonLabel: label,
				daemonBaseUrl: client.baseUrl,
				message: errorMessage(e)
			});
			return {
				baseUrl: client.baseUrl,
				label,
				sessions: []
			};
		}
		const jobsByRootId = {};
		const jobsErrorsByRootId = {};
		await Promise.all(sessions.map(async (session) => {
			try {
				jobsByRootId[session.id] = await client.getSessionJobs(session.id);
			} catch (e) {
				const message = errorMessage(e);
				jobsErrorsByRootId[session.id] = message;
				errors.push({
					daemonLabel: label,
					daemonBaseUrl: client.baseUrl,
					message,
					rootId: session.id
				});
			}
		}));
		return {
			baseUrl: client.baseUrl,
			label,
			sessions,
			jobsByRootId,
			jobsErrorsByRootId
		};
	})));
	return {
		...merged,
		errors: [...errors, ...merged.errors]
	};
}
function formatCostMicro(micro) {
	return `$${((micro ?? 0) / 1e6).toFixed(2)}`;
}

//#endregion
//#region src/lib/board.ts
const BUCKETS = [
	{
		id: "running",
		label: "Running",
		tone: "primary"
	},
	{
		id: "queued",
		label: "Queued",
		tone: "hollow"
	},
	{
		id: "done",
		label: "Done",
		tone: "success"
	},
	{
		id: "failed",
		label: "Failed",
		tone: "error"
	},
	{
		id: "stopped",
		label: "Stopped · Unknown",
		tone: "muted"
	}
];
function bucketFor(status) {
	switch ((status ?? "").trim().toLowerCase()) {
		case "running": return "running";
		case "queued": return "queued";
		case "done": return "done";
		case "error":
		case "timeout": return "failed";
		default: return "stopped";
	}
}
function toneForStatus(status) {
	switch ((status ?? "").trim().toLowerCase()) {
		case "running":
		case "live":
		case "connected": return "primary";
		case "queued":
		case "connecting":
		case "reconnecting": return "warning";
		case "done": return "success";
		case "error":
		case "timeout": return "error";
		default: return "muted";
	}
}
function connectionTone(status) {
	switch (status) {
		case "connected": return "success";
		case "connecting": return "warning";
		case "error": return "error";
		default: return "muted";
	}
}
function countByBucket(rows) {
	const counts = {
		running: 0,
		queued: 0,
		done: 0,
		failed: 0,
		stopped: 0
	};
	for (const row of rows) counts[bucketFor(row.status)] += 1;
	return counts;
}
function rowsForBucket(rows, bucket) {
	return rows.filter((row) => bucketFor(row.status) === bucket);
}
function totalCostMicro(rows) {
	let total = 0;
	for (const row of rows) total += row.costMicro ?? 0;
	return total;
}
function relativeTime(ns, nowMs = Date.now()) {
	if (!ns || ns <= 0) return "—";
	const ms = ns / 1e6;
	const diff = Math.max(0, nowMs - ms);
	const sec = Math.floor(diff / 1e3);
	if (sec < 60) return `${sec}s ago`;
	const min = Math.floor(sec / 60);
	if (min < 60) return `${min}m ago`;
	const hr = Math.floor(min / 60);
	if (hr < 24) return `${hr}h ago`;
	const days = Math.floor(hr / 24);
	if (days < 30) return `${days}d ago`;
	return new Date(ms).toISOString().slice(0, 10);
}
function blockKey(block) {
	switch (block.type) {
		case "text": return `text:${block.seq}`;
		case "tool_call": return `tool:${block.toolCallId}`;
		case "run_started":
		case "run_finished": return `${block.type}:${block.seq}`;
		case "custom": return `custom:${block.seq}`;
	}
}
function stringifyValue(v) {
	if (typeof v === "string") return v;
	try {
		return JSON.stringify(v, null, 2) ?? String(v);
	} catch {
		return String(v);
	}
}
/** Assistant events may carry an OpenAI-style content array as JSON;
* show the text parts when they do, otherwise the raw string unchanged. */
function readableText(raw) {
	const s = (raw ?? "").trim();
	if (!s.startsWith("{") || !s.includes("\"content\"")) return raw ?? "";
	try {
		const parsed = JSON.parse(s);
		if (!parsed || typeof parsed !== "object") return raw ?? "";
		const content = parsed.content;
		if (!Array.isArray(content)) return raw ?? "";
		const parts = [];
		for (const item of content) {
			if (!item || typeof item !== "object") continue;
			const rec = item;
			if (rec.type === "text" && typeof rec.text === "string") parts.push(rec.text);
		}
		return parts.length > 0 ? parts.join("\n\n") : raw ?? "";
	} catch {
		return raw ?? "";
	}
}
function toolSummary(args) {
	const flat = (args ?? "").replace(/\s+/g, " ").trim();
	if (!flat) return "";
	return flat.length > 60 ? `${flat.slice(0, 60)}…` : flat;
}
/** Name of the last uncompleted tool call in the conversation, if any. */
function lastPendingTool(blocks) {
	for (let i = blocks.length - 1; i >= 0; i--) {
		const b = blocks[i];
		if (b.type === "tool_call" && !b.complete) return b.name;
	}
	return null;
}

//#endregion
//#region src/ui/Dot.tsx
const TONE_CLASS = {
	primary: "bg-primary",
	success: "bg-success",
	warning: "bg-warning",
	error: "bg-destructive",
	muted: "bg-muted-foreground",
	hollow: "border border-primary"
};
function Dot(props) {
	return (() => {
		const __nsh_hv0 = element("view");
		bindProp(__nsh_hv0, "class", () => `h-2 w-2 shrink-0 rounded-full ${TONE_CLASS[props.tone]}${props.pulse ? " animate-pulse" : ""}`);
		return __nsh_hv0;
	})();
}

//#endregion
//#region src/components/Board.tsx
const __nsh_ht0$3 = template(["view", { class: "flex-1" }]);
const __nsh_ht1$3 = template([
	"text",
	{ class: "px-4 pt-3 text-sm text-muted-foreground" },
	"No connected daemon — add one from the top bar."
]);
const __nsh_ht2$2 = template([
	"text",
	{ class: "px-4 pt-3 text-sm text-muted-foreground" },
	"No root sessions yet."
]);
function SessionCard(props) {
	const session = () => props.row.session;
	return (() => {
		const __nsh_hv0 = element("view");
		prop(__nsh_hv0, "class", "gap-1.5 rounded-md border border-border bg-surface p-3 hover:bg-selection");
		prop(__nsh_hv0, "onPress", () => props.onOpen());
		const __nsh_hv1 = element("view");
		prop(__nsh_hv1, "class", "flex-row items-center gap-2");
		const __nsh_hv2 = element("text");
		prop(__nsh_hv2, "class", "flex-1 text-sm font-medium text-foreground");
		insert(__nsh_hv2, () => session().title || session().id);
		const __nsh_hv3 = element("text");
		prop(__nsh_hv3, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv3, () => relativeTime(session().updated_ns));
		append(__nsh_hv1, __nsh_hv2);
		append(__nsh_hv1, __nsh_hv3);
		insert(__nsh_hv1, component(Dot, {
			get tone() {
				return toneForStatus(props.row.status);
			},
			get pulse() {
				return props.row.status === "running";
			}
		}), __nsh_hv2);
		const __nsh_hv4 = element("text");
		prop(__nsh_hv4, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv4, () => `${session().id} · ${props.row.daemonLabel} · ${session().model || "—"}`);
		const __nsh_hv5 = element("view");
		prop(__nsh_hv5, "class", "flex-row items-center justify-between gap-2");
		const __nsh_hv6 = element("text");
		prop(__nsh_hv6, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv6, () => `${formatTokenCount(props.row.tokensIn)}↑ ${formatTokenCount(props.row.tokensOut)}↓ · ${formatCostMicro(props.row.costMicro)}`);
		append(__nsh_hv5, __nsh_hv6);
		insert(__nsh_hv5, () => props.row.descendantCount ? (() => {
			const __nsh_hv7 = element("text");
			prop(__nsh_hv7, "class", "text-xs text-purple");
			insert(__nsh_hv7, () => `⑂ ${props.row.descendantCount}`);
			return __nsh_hv7;
		})() : null);
		append(__nsh_hv0, __nsh_hv1);
		append(__nsh_hv0, __nsh_hv4);
		append(__nsh_hv0, __nsh_hv5);
		insert(__nsh_hv0, () => props.row.jobsError ? (() => {
			const __nsh_hv8 = element("text");
			prop(__nsh_hv8, "class", "text-xs text-warning");
			insert(__nsh_hv8, () => `jobs unavailable · ${props.row.jobsError}`);
			return __nsh_hv8;
		})() : null);
		return __nsh_hv0;
	})();
}
function Board(props) {
	const aggregated = signal(null);
	const loading = signal(false);
	const refreshTick = signal(0);
	let lastKey = "";
	const load = async () => {
		const clients = props.connections().filter((c) => c.status === "connected").map((c) => props.store.clientFor(c.baseUrl));
		loading.set(true);
		try {
			aggregated.set(await loadAggregatedSessions(clients));
		} finally {
			loading.set(false);
		}
	};
	effect(() => {
		const connected = props.connections().filter((c) => c.status === "connected");
		const key = `${refreshTick()}:${connected.map((c) => c.baseUrl).join("\n")}`;
		if (key === lastKey) return;
		lastKey = key;
		load();
	});
	effect(() => {
		let timer = null;
		const off = props.store.onEvent(() => {
			if (timer !== null) return;
			timer = setTimeout(() => {
				timer = null;
				refreshTick.set(refreshTick() + 1);
			}, 800);
		});
		return () => {
			off();
			if (timer !== null) clearTimeout(timer);
		};
	});
	const rows = () => aggregated()?.rows ?? [];
	const counts = () => countByBucket(rows());
	const connectedCount = () => props.connections().filter((c) => c.status === "connected").length;
	const renderColumn = (bucket) => (() => {
		const __nsh_hv9 = element("view");
		prop(__nsh_hv9, "class", "flex-1 gap-2 min-w-0");
		const __nsh_hv10 = element("view");
		prop(__nsh_hv10, "class", "flex-row items-center gap-2 rounded-md border border-border bg-surface px-3 py-2");
		const __nsh_hv11 = element("text");
		prop(__nsh_hv11, "class", "flex-1 text-xs font-semibold text-foreground");
		insert(__nsh_hv11, () => bucket.label);
		const __nsh_hv12 = element("text");
		prop(__nsh_hv12, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv12, () => rowsForBucket(rows(), bucket.id).length);
		append(__nsh_hv10, __nsh_hv11);
		append(__nsh_hv10, __nsh_hv12);
		insert(__nsh_hv10, component(Dot, {
			get tone() {
				return bucket.tone;
			},
			get pulse() {
				return bucket.id === "running";
			}
		}), __nsh_hv11);
		append(__nsh_hv9, __nsh_hv10);
		insert(__nsh_hv9, each(() => rowsForBucket(rows(), bucket.id), (row) => component(SessionCard, {
			get row() {
				return row();
			},
			onOpen: () => props.onOpenSession(row().daemonBaseUrl, row().session.id)
		}), (row) => `${row.daemonBaseUrl}:${row.session.id}`));
		return __nsh_hv9;
	})();
	return (() => {
		const __nsh_hv13 = element("view");
		prop(__nsh_hv13, "class", "flex-1");
		const __nsh_hv14 = element("view");
		prop(__nsh_hv14, "class", "flex-row items-center gap-3 border-b border-border px-4 py-2");
		const __nsh_hv17 = clone(__nsh_ht0$3);
		const __nsh_hv18 = element("text");
		prop(__nsh_hv18, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv18, () => `${rows().length} session(s) · ${formatCostMicro(totalCostMicro(rows()))} total`);
		append(__nsh_hv14, __nsh_hv17);
		append(__nsh_hv14, __nsh_hv18);
		insert(__nsh_hv14, () => BUCKETS.map((bucket) => (() => {
			const __nsh_hv15 = element("view");
			prop(__nsh_hv15, "class", "flex-row items-center gap-1.5");
			const __nsh_hv16 = element("text");
			prop(__nsh_hv16, "class", "text-xs text-muted-foreground");
			insert(__nsh_hv16, () => `${counts()[bucket.id]} ${bucket.label.toLowerCase()}`);
			append(__nsh_hv15, __nsh_hv16);
			insert(__nsh_hv15, component(Dot, {
				get tone() {
					return bucket.tone;
				},
				get pulse() {
					return bucket.id === "running";
				}
			}), __nsh_hv16);
			return __nsh_hv15;
		})()), __nsh_hv17);
		const __nsh_hv21 = element("scroll");
		prop(__nsh_hv21, "class", "flex-1");
		const __nsh_hv22 = element("view");
		prop(__nsh_hv22, "class", "flex-row items-start gap-3 p-4");
		insert(__nsh_hv22, () => BUCKETS.map((bucket) => renderColumn(bucket)));
		append(__nsh_hv21, __nsh_hv22);
		append(__nsh_hv13, __nsh_hv14);
		append(__nsh_hv13, __nsh_hv21);
		insert(__nsh_hv13, [
			() => aggregated()?.truncations.map((t) => (() => {
				const __nsh_hv19 = element("text");
				prop(__nsh_hv19, "class", "px-4 pt-2 text-xs text-warning");
				insert(__nsh_hv19, () => t.notice);
				return __nsh_hv19;
			})()),
			() => aggregated()?.errors.map((e) => (() => {
				const __nsh_hv20 = element("text");
				prop(__nsh_hv20, "class", "px-4 pt-2 text-xs text-destructive");
				insert(__nsh_hv20, () => `${e.daemonLabel}${e.rootId ? ` (${e.rootId})` : ""}: ${e.message}`);
				return __nsh_hv20;
			})()),
			() => connectedCount() === 0 && !loading() ? clone(__nsh_ht1$3) : rows().length === 0 && !loading() ? clone(__nsh_ht2$2) : null
		], __nsh_hv21);
		return __nsh_hv13;
	})();
}

//#endregion
//#region src/components/ConversationSheet.tsx
const __nsh_ht0$2 = template([
	"text",
	{ class: "text-xs text-muted-foreground" },
	"args"
]);
const __nsh_ht1$2 = template([
	"text",
	{ class: "text-xs text-muted-foreground" },
	"result"
]);
const __nsh_ht2$1 = template([
	"text",
	{ class: "py-1 text-center text-xs text-muted-foreground" },
	"run started"
]);
const __nsh_ht3 = template([
	"text",
	{ class: "py-1 text-center text-xs text-muted-foreground" },
	"run finished"
]);
const __nsh_ht4 = template([
	"text",
	{ class: "text-xs text-muted-foreground" },
	"No job data."
]);
const __nsh_ht5 = template([
	"text",
	{ class: "p-4 text-xs text-muted-foreground" },
	"No events yet."
]);
function BlockView(props) {
	const isOpen = () => !!props.expanded()[blockKey(props.block)];
	const toggle = () => props.onToggle(blockKey(props.block));
	const textRole = () => {
		const b = props.block;
		return b.type === "text" ? b.role : "";
	};
	const textBody = () => {
		const b = props.block;
		return b.type === "text" ? readableText(b.text) : "";
	};
	const toolName = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.name : "";
	};
	const toolArgs = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.args : "";
	};
	const toolResult = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.result : void 0;
	};
	const toolComplete = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.complete : true;
	};
	const customName = () => {
		const b = props.block;
		return b.type === "custom" ? b.name : "";
	};
	const customJson = () => {
		const b = props.block;
		return b.type === "custom" ? stringifyValue(b.value) : "";
	};
	return (() => {
		const __nsh_hv0 = element("view");
		insert(__nsh_hv0, [
			() => props.block.type === "text" ? textRole() === "user" ? (() => {
				const __nsh_hv1 = element("view");
				prop(__nsh_hv1, "class", "flex-row justify-end");
				const __nsh_hv2 = element("view");
				prop(__nsh_hv2, "class", "max-w-[80%] rounded-md bg-primary px-3 py-2");
				const __nsh_hv3 = element("text");
				prop(__nsh_hv3, "class", "text-sm text-primary-foreground");
				insert(__nsh_hv3, () => textBody());
				append(__nsh_hv2, __nsh_hv3);
				append(__nsh_hv1, __nsh_hv2);
				return __nsh_hv1;
			})() : (() => {
				const __nsh_hv4 = element("view");
				prop(__nsh_hv4, "class", "gap-1 rounded-md bg-surface px-3 py-2");
				const __nsh_hv5 = element("text");
				prop(__nsh_hv5, "class", "text-xs text-muted-foreground");
				insert(__nsh_hv5, () => textRole());
				const __nsh_hv6 = element("text");
				prop(__nsh_hv6, "class", "text-sm text-foreground");
				insert(__nsh_hv6, () => textBody());
				append(__nsh_hv4, __nsh_hv5);
				append(__nsh_hv4, __nsh_hv6);
				return __nsh_hv4;
			})() : null,
			() => props.block.type === "tool_call" ? (() => {
				const __nsh_hv7 = element("view");
				prop(__nsh_hv7, "class", "gap-1 rounded-md border border-border bg-surface p-2");
				const __nsh_hv8 = element("view");
				prop(__nsh_hv8, "class", "flex-row items-center gap-2");
				prop(__nsh_hv8, "onPress", toggle);
				const __nsh_hv9 = element("text");
				bindProp(__nsh_hv9, "class", () => toolComplete() ? "text-xs text-success" : "text-xs text-primary");
				insert(__nsh_hv9, () => toolComplete() ? "✓" : "●");
				const __nsh_hv10 = element("text");
				prop(__nsh_hv10, "class", "text-xs font-medium text-foreground");
				insert(__nsh_hv10, () => toolName());
				const __nsh_hv11 = element("text");
				prop(__nsh_hv11, "class", "flex-1 text-xs text-muted-foreground");
				insert(__nsh_hv11, () => toolSummary(toolArgs()));
				const __nsh_hv12 = element("text");
				prop(__nsh_hv12, "class", "text-xs text-muted-foreground");
				insert(__nsh_hv12, () => isOpen() ? "▾" : "▸");
				append(__nsh_hv8, __nsh_hv9);
				append(__nsh_hv8, __nsh_hv10);
				append(__nsh_hv8, __nsh_hv11);
				append(__nsh_hv8, __nsh_hv12);
				append(__nsh_hv7, __nsh_hv8);
				insert(__nsh_hv7, cond(() => isOpen(), () => (() => {
					const __nsh_hv13 = element("view");
					prop(__nsh_hv13, "class", "gap-1 pt-1");
					const __nsh_hv14 = clone(__nsh_ht0$2);
					const __nsh_hv15 = element("text");
					prop(__nsh_hv15, "class", "font-mono text-xs text-foreground");
					insert(__nsh_hv15, () => toolArgs() || "—");
					const __nsh_hv16 = clone(__nsh_ht1$2);
					const __nsh_hv17 = element("text");
					prop(__nsh_hv17, "class", "font-mono text-xs text-foreground");
					insert(__nsh_hv17, () => toolResult() !== void 0 ? String(toolResult() ?? "") : "—");
					append(__nsh_hv13, __nsh_hv14);
					append(__nsh_hv13, __nsh_hv15);
					append(__nsh_hv13, __nsh_hv16);
					append(__nsh_hv13, __nsh_hv17);
					return __nsh_hv13;
				})()));
				return __nsh_hv7;
			})() : null,
			() => props.block.type === "custom" ? (() => {
				const __nsh_hv18 = element("view");
				prop(__nsh_hv18, "class", "gap-1 rounded-md border border-border bg-surface p-2");
				const __nsh_hv19 = element("view");
				prop(__nsh_hv19, "class", "flex-row items-center gap-2");
				prop(__nsh_hv19, "onPress", toggle);
				const __nsh_hv20 = element("text");
				prop(__nsh_hv20, "class", "flex-1 text-xs text-muted-foreground");
				insert(__nsh_hv20, () => `custom · ${customName()}`);
				const __nsh_hv21 = element("text");
				prop(__nsh_hv21, "class", "text-xs text-muted-foreground");
				insert(__nsh_hv21, () => isOpen() ? "▾" : "▸");
				append(__nsh_hv19, __nsh_hv20);
				append(__nsh_hv19, __nsh_hv21);
				append(__nsh_hv18, __nsh_hv19);
				insert(__nsh_hv18, cond(() => isOpen(), () => (() => {
					const __nsh_hv22 = element("text");
					prop(__nsh_hv22, "class", "font-mono text-xs text-foreground");
					insert(__nsh_hv22, () => customJson());
					return __nsh_hv22;
				})()));
				return __nsh_hv18;
			})() : null,
			() => props.block.type === "run_started" ? clone(__nsh_ht2$1) : null,
			() => props.block.type === "run_finished" ? clone(__nsh_ht3) : null
		]);
		return __nsh_hv0;
	})();
}
function Conversation(props) {
	const summary = signal(null);
	const blocks = signal([]);
	const jobs = signal(null);
	const jobsError = signal(null);
	const loading = signal(true);
	const error = signal(null);
	const liveStatus = signal("connecting…");
	const eventCount = signal(0);
	const jobsOpen = signal(false);
	const expanded = signal({});
	effect(() => {
		const sessionId = props.sessionId;
		const client = untracked(() => props.client);
		let cancelled = false;
		let feed = null;
		let stream = null;
		loading.set(true);
		error.set(null);
		liveStatus.set("loading history…");
		jobsOpen.set(false);
		expanded.set({});
		(async () => {
			try {
				const data = await loadSessionDetail(client, sessionId);
				if (cancelled) return;
				feed = new SessionEventFeed(data.normalized, data.nextSinceSeq);
				summary.set(data.summary);
				blocks.set(feed.getBlocks());
				eventCount.set(feed.getEvents().length);
				jobs.set(data.jobs);
				jobsError.set(data.jobsError ?? null);
				loading.set(false);
				liveStatus.set("connecting live…");
				if (cancelled) return;
				const f = feed;
				stream = client.stream({
					resume: {
						sessionId,
						sinceSeq: f.resumeSeq()
					},
					onStatus: (status, err) => {
						if (cancelled) return;
						liveStatus.set(err ? `${status} — ${err}` : status);
					},
					onEvent: (e) => {
						if (cancelled) return;
						if (e.sessionId && e.sessionId !== sessionId) return;
						if (f.addLiveFrame(e)) {
							blocks.set(f.getBlocks());
							eventCount.set(f.getEvents().length);
						}
					}
				});
				stream.start().catch(() => {
					if (!cancelled) liveStatus.set("error");
				});
			} catch (e) {
				if (cancelled) return;
				loading.set(false);
				liveStatus.set("error");
				error.set(e instanceof Error ? e.message : String(e));
			}
		})();
		return () => {
			cancelled = true;
			stream?.stop();
		};
	});
	const currentSummary = () => summary();
	const jobRows = () => jobTreeRows(jobs());
	const descendants = () => jobRows().filter((r) => r.depth > 0).length;
	const jobStatus = () => {
		const list = jobs()?.jobs ?? [];
		const bySession = list.find((x) => x.session_id === props.sessionId);
		if (bySession) return bySession.status;
		return list.find((x) => x.parent_session === props.sessionId)?.status ?? "";
	};
	const activity = () => {
		if (loading()) return {
			tone: "muted",
			text: "loading…"
		};
		if (error()) return {
			tone: "error",
			text: "error"
		};
		const tool = lastPendingTool(blocks());
		if (tool) return {
			tone: "primary",
			text: `running · 正在跑 ${tool}`
		};
		const js = jobStatus();
		if (js) return {
			tone: toneForStatus(js),
			text: js === "running" ? "running" : js
		};
		if (liveStatus() === "connected") return {
			tone: "primary",
			text: "live"
		};
		if (liveStatus() === "error") return {
			tone: "error",
			text: "error"
		};
		return {
			tone: "muted",
			text: liveStatus()
		};
	};
	const toggle = (key) => {
		expanded.update((e) => ({
			...e,
			[key]: !e[key]
		}));
	};
	return (() => {
		const __nsh_hv23 = element("view");
		prop(__nsh_hv23, "class", "h-full flex-1 gap-0");
		const __nsh_hv24 = element("view");
		prop(__nsh_hv24, "class", "flex-row items-center gap-2 border-b border-border px-4 py-3");
		const __nsh_hv25 = element("view");
		prop(__nsh_hv25, "class", "flex-1 gap-0.5");
		const __nsh_hv26 = element("text");
		prop(__nsh_hv26, "class", "text-sm font-semibold text-foreground");
		insert(__nsh_hv26, () => currentSummary()?.title || currentSummary()?.id || props.sessionId);
		const __nsh_hv27 = element("text");
		prop(__nsh_hv27, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv27, () => props.daemonLabel ?? "");
		append(__nsh_hv25, __nsh_hv26);
		append(__nsh_hv25, __nsh_hv27);
		const __nsh_hv28 = element("view");
		prop(__nsh_hv28, "class", "flex-row items-center gap-1.5");
		const __nsh_hv29 = element("text");
		prop(__nsh_hv29, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv29, () => activity().text);
		append(__nsh_hv28, __nsh_hv29);
		insert(__nsh_hv28, component(Dot, {
			get tone() {
				return activity().tone;
			},
			get pulse() {
				return activity().tone === "primary";
			}
		}), __nsh_hv29);
		append(__nsh_hv24, __nsh_hv25);
		append(__nsh_hv24, __nsh_hv28);
		insert(__nsh_hv24, component(Button, {
			class: "rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection",
			onPress: () => props.onClose(),
			get children() {
				return "Close";
			}
		}));
		const __nsh_hv30 = element("view");
		prop(__nsh_hv30, "class", "border-b border-border px-4 py-2");
		const __nsh_hv31 = element("text");
		prop(__nsh_hv31, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv31, () => currentSummary() ? `${currentSummary().model || "—"} · effort ${currentSummary().effort || "—"} · ${formatTokenCount(currentSummary().tokens_in_total ?? 0)}↑ ${formatTokenCount(currentSummary().tokens_out_total ?? 0)}↓ · ${formatCostMicroDisplay(currentSummary().cost_micro_total ?? 0)} · ${relativeTime(currentSummary().updated_ns)}` : loading() ? "loading…" : "—");
		append(__nsh_hv30, __nsh_hv31);
		insert(__nsh_hv30, () => error() ? (() => {
			const __nsh_hv32 = element("text");
			prop(__nsh_hv32, "class", "text-xs text-destructive");
			insert(__nsh_hv32, () => `Failed to load session: ${error()}`);
			return __nsh_hv32;
		})() : null);
		const __nsh_hv33 = element("view");
		prop(__nsh_hv33, "class", "border-b border-border px-4 py-2");
		const __nsh_hv34 = element("view");
		prop(__nsh_hv34, "class", "flex-row items-center gap-2");
		prop(__nsh_hv34, "onPress", () => jobsOpen.set(!jobsOpen()));
		const __nsh_hv35 = element("text");
		prop(__nsh_hv35, "class", "flex-1 text-xs text-muted-foreground");
		insert(__nsh_hv35, () => jobsError() ? `swarm unavailable · ${jobsError()}` : `swarm · ${descendants()} agent(s) · ${eventCount()} event(s)`);
		const __nsh_hv36 = element("text");
		prop(__nsh_hv36, "class", "text-xs text-muted-foreground");
		insert(__nsh_hv36, () => jobsOpen() ? "▾" : "▸");
		append(__nsh_hv34, __nsh_hv35);
		append(__nsh_hv34, __nsh_hv36);
		append(__nsh_hv33, __nsh_hv34);
		insert(__nsh_hv33, cond(() => jobsOpen(), () => (() => {
			const __nsh_hv37 = element("view");
			prop(__nsh_hv37, "class", "gap-1 pt-2");
			insert(__nsh_hv37, [() => jobRows().length === 0 ? clone(__nsh_ht4) : null, () => jobRows().map((row) => (() => {
				const __nsh_hv38 = element("view");
				prop(__nsh_hv38, "class", "flex-row items-center gap-2 rounded-md px-2 py-1 hover:bg-selection");
				prop(__nsh_hv38, "onPress", () => {
					if (row.sessionId && row.sessionId !== props.sessionId) props.onOpenSession?.(row.sessionId);
				});
				const __nsh_hv39 = element("text");
				prop(__nsh_hv39, "class", "flex-1 text-xs text-foreground");
				insert(__nsh_hv39, () => `${row.title} (${row.sessionId || "—"}) — ${row.status}`);
				append(__nsh_hv38, __nsh_hv39);
				insert(__nsh_hv38, component(Dot, { get tone() {
					return toneForStatus(row.status);
				} }), __nsh_hv39);
				return __nsh_hv38;
			})())]);
			return __nsh_hv37;
		})()));
		const __nsh_hv40 = element("view");
		prop(__nsh_hv40, "class", "flex-1 min-h-0");
		insert(__nsh_hv40, component(list, {
			get each() {
				return blocks();
			},
			keyExtractor: (b) => blockKey(b),
			estimatedItemSize: 64,
			initialScrollAtEnd: true,
			maintainVisibleContentPosition: { autoscrollToBottomThreshold: 80 },
			class: "flex-1",
			contentClass: "gap-2 p-4",
			get empty() {
				return clone(__nsh_ht5);
			},
			get children() {
				return (b) => component(BlockView, {
					get block() {
						return b();
					},
					expanded,
					onToggle: toggle
				});
			}
		}));
		append(__nsh_hv23, __nsh_hv24);
		append(__nsh_hv23, __nsh_hv30);
		append(__nsh_hv23, __nsh_hv33);
		append(__nsh_hv23, __nsh_hv40);
		return __nsh_hv23;
	})();
}
function ConversationSheet(props) {
	return component(Sheet, {
		open: true,
		onOpenChange: ({ open }) => {
			if (!open) props.onClose();
		},
		side: "right",
		autoFocus: false,
		backdropClass: "bg-black/40",
		popupClass: "h-full w-[560px] max-w-full border-l border-border bg-background",
		accessibilityLabel: "Session conversation",
		get children() {
			return component(Conversation, {
				get client() {
					return props.client;
				},
				get sessionId() {
					return props.sessionId;
				},
				get daemonLabel() {
					return props.daemonLabel;
				},
				get onClose() {
					return props.onClose;
				},
				get onOpenSession() {
					return props.onOpenSession;
				}
			});
		}
	});
}

//#endregion
//#region src/ui/Field.tsx
function Field(props) {
	const line = signal();
	const message = () => props.error ?? props.help;
	return (() => {
		const __nsh_hv0 = element("view");
		prop(__nsh_hv0, "class", "gap-1.5");
		const __nsh_hv1 = element("text");
		prop(__nsh_hv1, "class", "text-sm font-medium text-foreground");
		insert(__nsh_hv1, () => props.label);
		const __nsh_hv2 = element("input");
		((__nsh_ho, __nsh_hk) => ref(__nsh_ho[__nsh_hk], __nsh_hv2) || (__nsh_ho[__nsh_hk] = __nsh_hv2))(props, "ref");
		bindProp(__nsh_hv2, "value", () => props.value);
		prop(__nsh_hv2, "onChange", ({ value }) => props.onChange(value));
		prop(__nsh_hv2, "onSubmit", () => props.onSubmit?.());
		bindProp(__nsh_hv2, "accessibilityLabel", () => props.label);
		bindProp(__nsh_hv2, "accessibilityState", () => ({ invalid: !!props.error }));
		bindProp(__nsh_hv2, "accessibilityDescribedBy", () => message() ? line() ?? null : null);
		bindProp(__nsh_hv2, "masked", () => props.masked);
		bindProp(__nsh_hv2, "keyboardType", () => props.keyboardType);
		bindProp(__nsh_hv2, "returnKeyType", () => props.returnKeyType);
		bindProp(__nsh_hv2, "class", () => `h-8 rounded-md border px-3 text-sm text-foreground ${props.error ? "border-destructive" : "border-input focus-visible:border-ring"}`);
		append(__nsh_hv0, __nsh_hv1);
		append(__nsh_hv0, __nsh_hv2);
		insert(__nsh_hv0, cond(() => message(), () => (() => {
			const __nsh_hv3 = element("text");
			ref(line, __nsh_hv3, "line");
			bindProp(__nsh_hv3, "class", () => `text-xs ${props.error ? "text-destructive" : "text-muted-foreground"}`);
			insert(__nsh_hv3, () => message());
			return __nsh_hv3;
		})()));
		return __nsh_hv0;
	})();
}

//#endregion
//#region src/components/DaemonSwitcher.tsx
const __nsh_ht0$1 = template([
	"text",
	{ class: "text-xs text-muted-foreground" },
	"▾"
]);
const __nsh_ht1$1 = template([
	"text",
	{ class: "text-sm text-muted-foreground" },
	"No daemons yet — use \"+ Daemon\"."
]);
const __nsh_ht2 = template([
	"text",
	{
		role: "header",
		class: "text-base font-semibold text-foreground"
	},
	"Add daemon"
]);
function DaemonSwitcher(props) {
	const dialogOpen = signal(false);
	const url = signal("");
	const token = signal("");
	const tried = signal(false);
	const primary = () => props.connections().find((c) => c.status === "connected") ?? props.connections()[0] ?? null;
	const triggerLabel = () => {
		const p = primary();
		return p ? daemonLabelFor(p.baseUrl) : "No daemon";
	};
	const urlError = () => tried() && !url().trim() ? "Enter a daemon URL, e.g. http://127.0.0.1:8787." : null;
	const submit = () => {
		tried.set(true);
		if (urlError()) return;
		const base = props.store.addConnection(url().trim(), token().trim()).baseUrl;
		url.set("");
		token.set("");
		tried.set(false);
		dialogOpen.set(false);
		props.store.connect(base);
	};
	return [
		component(Popover, {
			popupClass: "w-[420px] rounded-md border border-border bg-surface p-3",
			get trigger() {
				return component(Button, {
					class: "flex-row items-center gap-2 rounded-md border border-border bg-surface px-3 py-1.5 text-foreground hover:bg-selection",
					accessibilityLabel: "Daemon connections",
					get children() {
						return [
							component(Dot, { get tone() {
								return primary() ? connectionTone(primary().status) : "muted";
							} }),
							(() => {
								const __nsh_hv0 = element("text");
								prop(__nsh_hv0, "class", "text-sm text-foreground");
								insert(__nsh_hv0, () => triggerLabel());
								return __nsh_hv0;
							})(),
							clone(__nsh_ht0$1)
						];
					}
				});
			},
			get children() {
				return (() => {
					const __nsh_hv1 = element("view");
					prop(__nsh_hv1, "class", "gap-2");
					insert(__nsh_hv1, [() => props.connections().length === 0 ? clone(__nsh_ht1$1) : null, () => props.connections().map((conn) => (() => {
						const __nsh_hv2 = element("view");
						prop(__nsh_hv2, "class", "gap-1 rounded-md border border-border bg-background p-2");
						const __nsh_hv3 = element("view");
						prop(__nsh_hv3, "class", "flex-row items-center gap-2");
						const __nsh_hv4 = element("text");
						prop(__nsh_hv4, "class", "flex-1 text-sm text-foreground");
						insert(__nsh_hv4, () => daemonLabelFor(conn.baseUrl));
						const __nsh_hv5 = element("text");
						prop(__nsh_hv5, "class", "text-xs text-muted-foreground");
						insert(__nsh_hv5, () => conn.status);
						append(__nsh_hv3, __nsh_hv4);
						append(__nsh_hv3, __nsh_hv5);
						insert(__nsh_hv3, component(Dot, { get tone() {
							return connectionTone(conn.status);
						} }), __nsh_hv4);
						const __nsh_hv6 = element("text");
						prop(__nsh_hv6, "class", "text-xs text-muted-foreground");
						insert(__nsh_hv6, () => conn.baseUrl);
						const __nsh_hv8 = element("view");
						prop(__nsh_hv8, "class", "flex-row gap-2 pt-1");
						insert(__nsh_hv8, [
							component(Button, {
								class: "rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection",
								onPress: () => props.store.connect(conn.baseUrl),
								get children() {
									return "Reconnect";
								}
							}),
							component(Button, {
								class: "rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection",
								onPress: () => props.store.disconnect(conn.baseUrl),
								get children() {
									return "Disconnect";
								}
							}),
							component(Button, {
								class: "rounded-md border border-border px-2 py-1 text-xs text-destructive hover:bg-selection",
								onPress: () => props.store.removeConnection(conn.baseUrl),
								get children() {
									return "Delete";
								}
							})
						]);
						append(__nsh_hv2, __nsh_hv3);
						append(__nsh_hv2, __nsh_hv6);
						append(__nsh_hv2, __nsh_hv8);
						insert(__nsh_hv2, () => conn.error ? (() => {
							const __nsh_hv7 = element("text");
							prop(__nsh_hv7, "class", "text-xs text-destructive");
							insert(__nsh_hv7, () => conn.error);
							return __nsh_hv7;
						})() : null, __nsh_hv8);
						return __nsh_hv2;
					})())]);
					return __nsh_hv1;
				})();
			}
		}),
		component(Button, {
			class: "rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-foreground hover:bg-selection",
			onPress: () => dialogOpen.set(true),
			get children() {
				return "+ Daemon";
			}
		}),
		component(Dialog, {
			get open() {
				return dialogOpen();
			},
			onOpenChange: ({ open }) => dialogOpen.set(open),
			accessibilityLabel: "Add daemon",
			animation: "fade",
			backdropClass: "bg-black/40",
			class: "m-auto w-[420px] max-w-full gap-4 rounded-md border border-border bg-surface p-5",
			get children() {
				return [
					clone(__nsh_ht2),
					component(Field, {
						label: "Daemon URL",
						get value() {
							return url();
						},
						get onChange() {
							return url.set;
						},
						get error() {
							return urlError();
						},
						keyboardType: "url",
						returnKeyType: "next"
					}),
					component(Field, {
						label: "Token",
						get value() {
							return token();
						},
						get onChange() {
							return token.set;
						},
						masked: true,
						returnKeyType: "done",
						onSubmit: submit
					}),
					(() => {
						const __nsh_hv9 = element("view");
						prop(__nsh_hv9, "class", "flex-row justify-end gap-2");
						insert(__nsh_hv9, [component(Button, {
							class: "rounded-md border border-border px-3 py-1.5 text-sm text-foreground hover:bg-selection",
							onPress: () => dialogOpen.set(false),
							get children() {
								return "Cancel";
							}
						}), component(Button, {
							class: "rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground hover:bg-selection",
							onPress: submit,
							get children() {
								return "Add & connect";
							}
						})]);
						return __nsh_hv9;
					})()
				];
			}
		})
	];
}

//#endregion
//#region App.tsx
const __nsh_ht0 = template([
	"text",
	{ class: "text-base font-semibold text-foreground" },
	"OIR Panel"
]);
const __nsh_ht1 = template(["view", { class: "flex-1" }]);
/**
* NSH web runtime has no usable `globalThis.location`/`history`, so
* build the bootstrap location from `UrlScheme`: `url()` is the page
* address (fragment included on the web) and `setUrl()` replaces the
* current history entry, i.e. `history.replaceState`. Returns
* undefined when there is no absolute http(s) page address.
*/
function pageLocation() {
	const href = UrlScheme.url();
	if (!href || !/^https?:\/\//i.test(href)) return void 0;
	const origin = originOf(href);
	if (!origin || origin === "null") return void 0;
	return {
		href,
		origin,
		replaceState: (url) => UrlScheme.setUrl(url)
	};
}
const store = new ConnectionStore();
const connections = signal(store.getSnapshot());
store.subscribe((states) => connections.set(states));
const selected = signal(null);
function App() {
	effect(() => {
		const loc = pageLocation();
		if (loc) store.bootstrap(loc);
		for (const conn of store.listConnections()) if (conn.token) store.connect(conn.baseUrl);
	});
	const sel = () => selected();
	return (() => {
		const __nsh_hv0 = element("view");
		prop(__nsh_hv0, "class", "flex-1 bg-background");
		const __nsh_hv1 = element("view");
		prop(__nsh_hv1, "class", "flex-row items-center gap-3 border-b border-border px-4 py-2");
		const __nsh_hv2 = clone(__nsh_ht0);
		const __nsh_hv3 = clone(__nsh_ht1);
		append(__nsh_hv1, __nsh_hv2);
		append(__nsh_hv1, __nsh_hv3);
		insert(__nsh_hv1, component(DaemonSwitcher, {
			store,
			connections: () => connections()
		}), __nsh_hv3);
		append(__nsh_hv0, __nsh_hv1);
		insert(__nsh_hv0, [component(Board, {
			store,
			connections: () => connections(),
			onOpenSession: (baseUrl, sessionId) => selected.set({
				baseUrl,
				sessionId
			})
		}), () => sel() ? component(ConversationSheet, {
			get client() {
				return store.clientFor(sel().baseUrl);
			},
			get sessionId() {
				return sel().sessionId;
			},
			get daemonLabel() {
				return daemonLabelFor(sel().baseUrl);
			},
			onClose: () => selected.set(null),
			onOpenSession: (sessionId) => {
				const cur = selected();
				if (cur) selected.set({
					baseUrl: cur.baseUrl,
					sessionId
				});
			}
		}) : null]);
		return __nsh_hv0;
	})();
}
mount(App);

//#endregion