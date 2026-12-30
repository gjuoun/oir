// SSE over fetch streaming (EventSource cannot send Authorization),
// global/per-session resume cursors, and reconnect with backoff.
import { DaemonError, redactToken } from "./errors.ts";
import type {
	BackoffOptions,
	FetchFn,
	SleepFn,
	SseFrame,
	StreamEvent,
	StreamResume,
} from "./types.ts";

export const DEFAULT_BACKOFF: Required<BackoffOptions> = {
	initialMs: 500,
	maxMs: 15_000,
	factor: 2,
};

/** Delay for the `attempt`-th consecutive failure (0-based), capped. */
export function backoffDelay(attempt: number, opts?: BackoffOptions): number {
	const o = { ...DEFAULT_BACKOFF, ...opts };
	const delay = o.initialMs * Math.pow(o.factor, Math.max(0, attempt));
	return Math.min(o.maxMs, delay);
}

export function defaultSleep(ms: number): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Incremental SSE frame parser. Feed arbitrary chunks (frames and lines
 * may be split across chunks); comment lines such as the `: heartbeat`
 * keep-alive are dropped. Frames are emitted on the blank line that
 * terminates them, or by `flush()` at end of stream.
 */
export class SseParser {
	private buffer = "";
	push(chunk: string): SseFrame[] {
		// Normalize CRLF over the joined buffer, holding a trailing CR
		// back: a chunk boundary between CR and LF must not turn one
		// CRLF into two LFs (which would split a multi-line data frame
		// at the blank line). The held CR rejoins the next chunk before
		// normalization, so "\r" at a chunk end + "\n" starting the
		// next chunk collapses to a single "\n".
		let text = this.buffer + chunk;
		let heldCR = "";
		if (text.endsWith("\r")) {
			heldCR = "\r";
			text = text.slice(0, -1);
		}
		text = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
		this.buffer = text + heldCR;
		const frames: SseFrame[] = [];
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
	flush(): SseFrame[] {
		// Whole-body helper only (parseSseFrames): normalize any held
		// trailing CR before parsing the unterminated tail.
		const block = this.buffer.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
		this.buffer = "";
		const frame = parseBlock(block);
		return frame ? [frame] : [];
	}
}

function parseBlock(block: string): SseFrame | null {
	let id: string | undefined;
	let event = "message";
	const dataLines: string[] = [];
	for (const line of block.split("\n")) {
		if (!line || line.startsWith(":")) continue; // blank / comment (heartbeat)
		const colon = line.indexOf(":");
		const field = colon >= 0 ? line.slice(0, colon) : line;
		let value = colon >= 0 ? line.slice(colon + 1) : "";
		if (value.startsWith(" ")) value = value.slice(1);
		if (field === "data") dataLines.push(value);
		else if (field === "event") event = value;
		else if (field === "id" && !value.includes("\0")) id = value;
	}
	if (dataLines.length === 0) return null;
	const frame: SseFrame = { event, data: dataLines.join("\n") };
	if (id !== undefined) frame.id = id;
	return frame;
}

/** Parse a whole SSE body at once (tests, non-streaming callers). */
export function parseSseFrames(text: string): SseFrame[] {
	const parser = new SseParser();
	return [...parser.push(text), ...parser.flush()];
}

export function stripTrailingSlashes(url: string): string {
	return url.replace(/\/+$/, "");
}

/**
 * Normalize a hand-entered daemon URL: scheme, no trailing slashes,
 * and — critical for token hygiene — no query string or fragment, so a
 * baseUrl carrying ?token=… or #… can never put a credential into a
 * request/stream URL.
 */
export function normalizeBaseUrl(input: string): string {
	let raw = input.trim();
	if (!raw) throw new DaemonError(0, "invalid", "daemon URL is empty");
	if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) raw = `http://${raw}`;
	try {
		const url = new URL(raw);
		if (!url.host) throw new Error("no host");
		// Drop any query/fragment (never carry a token there); path kept.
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
export function buildStreamRequest(
	baseUrl: string,
	resume?: StreamResume,
): { url: string; lastEventId?: string } {
	const base = stripTrailingSlashes(baseUrl.trim());
	const params = new URLSearchParams();
	const lastEventId = resume?.lastEventId ?? resume?.sinceId;
	if (resume?.sinceSeq !== undefined && resume.sinceSeq !== null && !resume.sessionId) {
		throw new DaemonError(
			400,
			"invalid",
			"since_seq is a per-session cursor: pass session_id with since_seq, or resume the global stream with since_id",
		);
	}
	if (resume?.sessionId) {
		params.set("session_id", resume.sessionId);
		if (resume.sinceSeq !== undefined && resume.sinceSeq !== null) {
			params.set("since_seq", String(resume.sinceSeq));
		}
	}
	if (lastEventId !== undefined && lastEventId !== null && lastEventId !== "") {
		params.set("since_id", String(lastEventId));
	}
	const qs = params.toString();
	const url = `${base}/api/stream${qs ? `?${qs}` : ""}`;
	const out: { url: string; lastEventId?: string } = { url };
	if (lastEventId !== undefined && lastEventId !== null && lastEventId !== "") {
		out.lastEventId = String(lastEventId);
	}
	return out;
}

export type StreamStatusListener = (
	status: "connecting" | "connected" | "error",
	error?: string,
) => void;

export interface StreamConnectionOptions {
	baseUrl: string;
	token?: string;
	fetchFn?: FetchFn;
	sleep?: SleepFn;
	backoff?: BackoffOptions;
	resume?: StreamResume;
	onEvent?: (event: StreamEvent) => void;
	onStatus?: StreamStatusListener;
}

function decodeChunk(chunk: unknown, decoder: TextDecoder | null): string {
	if (typeof chunk === "string") return chunk;
	if (chunk instanceof Uint8Array) {
		return decoder ? decoder.decode(chunk, { stream: true }) : String.fromCharCode(...chunk);
	}
	if (chunk instanceof ArrayBuffer) {
		return decoder ? decoder.decode(new Uint8Array(chunk), { stream: true }) : "";
	}
	if (ArrayBuffer.isView(chunk)) {
		const bytes = new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
		return decoder ? decoder.decode(bytes, { stream: true }) : "";
	}
	return chunk == null ? "" : String(chunk);
}

function toStreamEvent(frame: SseFrame): StreamEvent {
	let data: unknown = frame.data;
	try {
		data = JSON.parse(frame.data);
	} catch {
		// Raw (non-JSON) payload: keep the string.
	}
	const ev: StreamEvent = { event: frame.event, data, raw: frame.data };
	if (frame.id !== undefined) {
		ev.id = frame.id;
		const n = Number(frame.id);
		if (Number.isFinite(n)) ev.globalId = n;
	}
	if (data && typeof data === "object") {
		const rec = data as Record<string, unknown>;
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
function idGreater(a: string, b: string): boolean {
	const an = Number(a);
	const bn = Number(b);
	if (Number.isFinite(an) && Number.isFinite(bn) && a.trim() !== "" && b.trim() !== "") return an > bn;
	return a > b;
}

export class StreamConnection {
	readonly baseUrl: string;
	// #private: a token must not be enumerable/accessible when the
	// stream object is logged or dumped.
	#token: string | undefined;
	private readonly fetchFn: FetchFn;
	private readonly sleep: SleepFn;
	private readonly backoff?: BackoffOptions;
	private readonly onEvent?: (event: StreamEvent) => void;
	private readonly onStatus?: StreamStatusListener;
	private resume: StreamResume;
	private stopped = false;
	private controller: AbortController | null = null;
	private running: Promise<void> | null = null;

	lastEventId: string | undefined;
	private readonly lastSeqBySession = new Map<string, number>();

	constructor(opts: StreamConnectionOptions) {
		this.baseUrl = normalizeBaseUrl(opts.baseUrl);
		this.#token = opts.token || undefined;
		this.fetchFn = opts.fetchFn ?? ((url, init) => fetch(url, init));
		this.sleep = opts.sleep ?? defaultSleep;
		this.backoff = opts.backoff;
		this.onEvent = opts.onEvent;
		this.onStatus = opts.onStatus;
		this.resume = { ...(opts.resume ?? {}) };
		this.lastEventId =
			opts.resume?.lastEventId != null
				? String(opts.resume.lastEventId)
				: opts.resume?.sinceId != null
					? String(opts.resume.sinceId)
					: undefined;
		if (opts.resume?.sessionId && typeof opts.resume.sinceSeq === "number") {
			this.lastSeqBySession.set(opts.resume.sessionId, opts.resume.sinceSeq);
		}
	}

	get stoppedFlag(): boolean {
		return this.stopped;
	}

	seqFor(sessionId: string): number | undefined {
		return this.lastSeqBySession.get(sessionId);
	}

	start(): Promise<void> {
		if (!this.running) this.running = this.loop();
		return this.running;
	}

	stop(): void {
		this.stopped = true;
		try {
			this.controller?.abort();
		} catch {
			// Already aborted / unavailable: the loop checks `stopped`.
		}
	}

	private currentResume(): StreamResume {
		const resume: StreamResume = { ...this.resume };
		if (this.lastEventId !== undefined) resume.lastEventId = this.lastEventId;
		if (resume.sessionId) {
			const seq = this.lastSeqBySession.get(resume.sessionId);
			if (seq !== undefined) resume.sinceSeq = seq;
		} else {
			// Global mode must never carry a bare since_seq.
			delete resume.sinceSeq;
		}
		return resume;
	}

	private emit(ev: StreamEvent): void {
		// Cursors only advance (max): out-of-order frames must not regress
		// the reconnect position held in lastEventId / lastSeqBySession.
		if (ev.id !== undefined && (this.lastEventId === undefined || idGreater(ev.id, this.lastEventId))) {
			this.lastEventId = ev.id;
		}
		if (ev.sessionId && typeof ev.seq === "number") {
			const prev = this.lastSeqBySession.get(ev.sessionId);
			if (prev === undefined || ev.seq > prev) this.lastSeqBySession.set(ev.sessionId, ev.seq);
		}
		this.onEvent?.(ev);
	}

	private async loop(): Promise<void> {
		let attempt = 0;
		while (!this.stopped) {
			this.onStatus?.("connecting");
			let failure: string | null = null;
			try {
				const { url, lastEventId } = buildStreamRequest(this.baseUrl, this.currentResume());
				const headers: Record<string, string> = { Accept: "text/event-stream" };
				if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
				if (lastEventId !== undefined) headers["Last-Event-ID"] = lastEventId;
				this.controller = new AbortController();
				const resp = await this.fetchFn(url, { headers, signal: this.controller.signal });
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
				} else if (!resp.body) {
					failure = "stream response has no body";
				} else {
					this.onStatus?.("connected");
					const parser = new SseParser();
					const decoder = typeof TextDecoder !== "undefined" ? new TextDecoder() : null;
					const reader = resp.body.getReader();
					let sawFrame = false;
					for (;;) {
						if (this.stopped) break;
						const { done, value } = await reader.read();
						if (done) break;
						for (const frame of parser.push(decodeChunk(value, decoder))) {
							sawFrame = true;
							attempt = 0;
							this.emit(toStreamEvent(frame));
						}
					}
					// Deliberately NO flush at EOF: an unterminated tail is a
					// truncated frame — dispatching it (via decoder/parser
					// flush) would advance resume cursors (global id,
					// per-session seq) past bytes the peer never finished.
					// The incomplete tail is discarded with this parser;
					// only \n\n-terminated frames above dispatch and move
					// cursors. (flush() remains for parseSseFrames, the
					// whole-body helper.)
					try {
						await reader.cancel?.();
					} catch {
						// Reader already closed.
					}
					if (this.stopped) break;
					failure = "stream ended"; void sawFrame;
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
}