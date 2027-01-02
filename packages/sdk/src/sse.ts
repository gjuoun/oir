// Pure-TS SSE parser / resume request builder / baseUrl normalization.
// Semantics match apps/panel/src/lib/sse.ts exactly (the wasm core has the
// same parser in Rust; this module is both the incremental chunk splitter
// and the fallback when the wasm module cannot be loaded).
import { BARE_SINCE_SEQ_MESSAGE, OirError } from "./errors.ts";
import type { SseFrame, StreamEvent, StreamResume } from "./types.ts";

export function stripTrailingSlashes(url: string): string {
  return url.replace(/\/+$/, "");
}

/**
 * Normalize a hand-entered daemon URL: default http:// scheme, no trailing
 * slashes, and — critical for token hygiene — no query string or fragment,
 * so a baseUrl carrying ?token=… or #… can never put a credential into a
 * request/stream URL.
 */
export function normalizeBaseUrl(input: string): string {
  let raw = input.trim();
  if (!raw) throw new OirError(0, "invalid", "daemon URL is empty");
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) raw = `http://${raw}`;
  try {
    const url = new URL(raw);
    if (!url.host) throw new Error("no host");
    url.search = "";
    url.hash = "";
    return stripTrailingSlashes(url.href);
  } catch {
    throw new OirError(0, "invalid", "invalid daemon URL");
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
  const hasSinceSeq = resume?.sinceSeq !== undefined && resume?.sinceSeq !== null;
  if (hasSinceSeq && !resume?.sessionId) {
    throw new OirError(400, "invalid", BARE_SINCE_SEQ_MESSAGE);
  }
  if (resume?.sessionId) {
    params.set("session_id", resume.sessionId);
    if (hasSinceSeq && resume.sinceSeq !== undefined) {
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

/**
 * Incremental SSE frame parser. Feed arbitrary chunks (frames and lines
 * may be split across chunks); comment lines such as the `: heartbeat`
 * keep-alive are dropped. Frames are emitted on the blank line that
 * terminates them, or by `flush()` for whole-body parsing.
 */
export class SseParser {
  private buffer = "";
  push(chunk: string): SseFrame[] {
    // Normalize CRLF over the joined buffer, holding a trailing CR back:
    // a chunk boundary between CR and LF must not turn one CRLF into two
    // LFs (which would split a multi-line data frame at the blank line).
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
    // Whole-body helper only: normalize any held trailing CR before
    // parsing the unterminated tail.
    const block = this.buffer.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
    this.buffer = "";
    const frame = parseBlock(block);
    return frame ? [frame] : [];
  }
}

/** Parse a whole SSE body at once (push + flush). */
export function parseSseFramesTs(text: string): SseFrame[] {
  const parser = new SseParser();
  return [...parser.push(text), ...parser.flush()];
}

const I64_MIN = -9_223_372_036_854_775_808n;
const I64_MAX = 9_223_372_036_854_775_807n;

function parseGlobalId(id: string): number | undefined {
  const trimmed = id.trim();
  if (trimmed === "") return 0;
  if (!/^[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?$/.test(trimmed)) return undefined;
  const n = Number(trimmed);
  if (!Number.isFinite(n) || !Number.isInteger(n)) return undefined;
  const bi = BigInt(n);
  if (bi < I64_MIN || bi > I64_MAX) return undefined;
  return n;
}

/** Convert one raw SSE frame into a dispatched stream event (TS path). */
export function toStreamEventTs(frame: SseFrame): StreamEvent {
  let data: unknown = frame.data;
  try {
    data = JSON.parse(frame.data);
  } catch {
    // Raw (non-JSON) payload: keep the string.
  }
  const ev: StreamEvent = { event: frame.event, data, raw: frame.data };
  if (frame.id !== undefined) {
    ev.id = frame.id;
    const gid = parseGlobalId(frame.id);
    if (gid !== undefined) ev.globalId = gid;
  }
  if (data && typeof data === "object") {
    const rec = data as Record<string, unknown>;
    if (typeof rec.session_id === "string") ev.sessionId = rec.session_id;
    if (typeof rec.seq === "number" && Number.isInteger(rec.seq)) ev.seq = rec.seq;
  }
  return ev;
}

export function decodeChunk(chunk: unknown, decoder: TextDecoder | null): string {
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
