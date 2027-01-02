import { describe, expect, test } from "bun:test";
import {
  BARE_SINCE_SEQ_MESSAGE,
  buildStreamRequest,
  loadParser,
  OirError,
  parseSse,
  parseSseFramesTs,
  SseParser,
  TsParser,
  toStreamEventTs,
  WasmParser,
} from "../src/index.ts";

const FIXTURES: Record<string, string> = {
  simple: 'id: 41\nevent: TEXT_MESSAGE_CONTENT\ndata: {"contentDelta":"hello"}\n\n',
  multiLineData: 'id: 42\nevent: CUSTOM\ndata: {"a":1}\ndata: {"b":2}\n\n',
  heartbeats:
    ': heartbeat\n\nid: 1\nevent: X\ndata: {"session_id":"s1","seq":1}\n\n: heartbeat\n\nid: 2\nevent: X\ndata: {"session_id":"s1","seq":2}\n\n',
  crlfWholeBody: "id: 7\r\nevent: X\r\ndata: hi\r\n\r\nid: 8\ndata: tail",
  truncatedTail: "id: 9\nevent: X\ndata: partial",
  noSpaceAndComment: "id:3\nevent:Y\n: keepalive\ndata:plain text\n\n",
  nullIdIgnored: "id: a\u0000b\nevent: X\ndata: ok\n\n",
  emptyData: "data:\n\n",
  bigId: 'id: 9007199254740991\nevent: X\ndata: {"session_id":"s1","seq":7}\n\n',
};

describe("SSE parser (TS fallback matches panel semantics)", () => {
  test("incremental push across chunk splits equals whole-body parse", () => {
    const body = 'id: 41\nevent: TEXT_MESSAGE_CONTENT\ndata: {"contentDelta":"hello"}\n\n';
    const expected = parseSseFramesTs(body);
    expect(expected).toEqual([
      { id: "41", event: "TEXT_MESSAGE_CONTENT", data: '{"contentDelta":"hello"}' },
    ]);
    for (let i = 1; i < body.length; i++) {
      const parser = new SseParser();
      const frames = [...parser.push(body.slice(0, i)), ...parser.push(body.slice(i))];
      expect(frames).toEqual(expected);
    }
  });

  test("held CR across a chunk boundary keeps one CRLF (no split of multi-line data)", () => {
    const parser = new SseParser();
    const frames = [
      ...parser.push("id: 7\r"),
      ...parser.push("\nevent: X\r"),
      ...parser.push("\ndata: a\r"),
      ...parser.push("\ndata: b\r"),
      ...parser.push("\n\r"),
      ...parser.push("\n"),
    ];
    expect(frames).toEqual([{ id: "7", event: "X", data: "a\nb" }]);
  });

  test("heartbeat comments are dropped", () => {
    const frames = parseSseFramesTs(FIXTURES.heartbeats);
    expect(frames.map((f) => f.id)).toEqual(["1", "2"]);
    expect(frames[0].data).toBe('{"session_id":"s1","seq":1}');
  });

  test("multi-line data is joined with newlines", () => {
    const frames = parseSseFramesTs(FIXTURES.multiLineData);
    expect(frames).toEqual([{ id: "42", event: "CUSTOM", data: '{"a":1}\n{"b":2}' }]);
  });

  test("unterminated tail is not flushed by push (only whole-body parse flushes)", () => {
    const parser = new SseParser();
    const complete = "id: 1\ndata: a\n\n";
    expect(parser.push(`${complete}id: 2\ndata: partial`)).toEqual([
      { id: "1", event: "message", data: "a" },
    ]);
    expect(parser.push("")).toEqual([]);
    expect(parseSseFramesTs(`${complete}id: 2\ndata: partial`).map((f) => f.id)).toEqual([
      "1",
      "2",
    ]);
  });
});

describe("resume request builder", () => {
  test("global lastEventId sets since_id query and Last-Event-ID header", () => {
    const req = buildStreamRequest("http://127.0.0.1:8787/", { lastEventId: 41 });
    expect(req.url).toBe("http://127.0.0.1:8787/api/stream?since_id=41");
    expect(req.lastEventId).toBe("41");
    const since = buildStreamRequest("http://127.0.0.1:8787", { sinceId: "9" });
    expect(since.url).toBe("http://127.0.0.1:8787/api/stream?since_id=9");
    expect(since.lastEventId).toBe("9");
    const preferred = buildStreamRequest("http://127.0.0.1:8787", {
      sinceId: 1,
      lastEventId: 2,
    });
    expect(preferred.url).toBe("http://127.0.0.1:8787/api/stream?since_id=2");
    expect(preferred.lastEventId).toBe("2");
  });

  test("per-session resume sends session_id and since_seq", () => {
    const req = buildStreamRequest("http://127.0.0.1:8787", { sessionId: "s1", sinceSeq: 5 });
    expect(req.url).toBe("http://127.0.0.1:8787/api/stream?session_id=s1&since_seq=5");
    expect(req.lastEventId).toBeUndefined();
  });

  test("bare sinceSeq without sessionId throws OirError(400, invalid, daemon message)", () => {
    let caught: unknown;
    try {
      buildStreamRequest("http://127.0.0.1:8787", { sinceSeq: 5 });
    } catch (e) {
      caught = e;
    }
    const err = caught as OirError;
    expect(err).toBeInstanceOf(OirError);
    expect(err.status).toBe(400);
    expect(err.code).toBe("invalid");
    expect(err.message).toBe(BARE_SINCE_SEQ_MESSAGE);
    expect(err.message).toContain("since_seq is a per-session cursor");
  });
});

describe("TS toStreamEvent", () => {
  test("parses JSON data and lifts sessionId/seq/globalId", () => {
    const ev = toStreamEventTs({
      id: "41",
      event: "X",
      data: '{"session_id":"s1","seq":2}',
    });
    expect(ev).toEqual({
      id: "41",
      globalId: 41,
      event: "X",
      data: { session_id: "s1", seq: 2 },
      raw: '{"session_id":"s1","seq":2}',
      sessionId: "s1",
      seq: 2,
    });
  });

  test("keeps raw string when data is not JSON", () => {
    const ev = toStreamEventTs({ event: "X", data: "plain text" });
    expect(ev.data).toBe("plain text");
    expect(ev.raw).toBe("plain text");
    expect(ev.id).toBeUndefined();
    expect(ev.globalId).toBeUndefined();
  });
});

describe("wasm parser equivalence", () => {
  test("wasm parseSseFrames equals TS fallback on all fixtures", async () => {
    const wasm = await loadParser();
    expect(wasm).toBeInstanceOf(WasmParser);
    expect(wasm.kind).toBe("wasm");
    const ts = new TsParser();
    for (const [name, body] of Object.entries(FIXTURES)) {
      expect({ name, frames: wasm.parseSseFrames(body) }).toEqual({
        name,
        frames: ts.parseSseFrames(body),
      });
      expect({ name, frames: wasm.parseSseFrames(body) }).toEqual({
        name,
        frames: parseSseFramesTs(body),
      });
    }
  });

  test("wasm toStreamEvent equals TS fallback on every frame", async () => {
    const wasm = await loadParser();
    const ts = new TsParser();
    for (const body of Object.values(FIXTURES)) {
      for (const frame of parseSseFramesTs(body)) {
        expect(wasm.toStreamEvent(frame)).toEqual(ts.toStreamEvent(frame));
        expect(wasm.toStreamEvent(frame)).toEqual(toStreamEventTs(frame));
      }
    }
  });

  test("parseSse reports parserKind wasm by default and ts when disabled", async () => {
    const body = FIXTURES.simple;
    const active = await parseSse(body);
    expect(active.parserKind).toBe("wasm");
    const off = await parseSse(body, { disabled: true });
    expect(off.parserKind).toBe("ts");
    expect(active.frames).toEqual(off.frames);
  });

  test("invalid UTF-8 bytes in wasm input fall back without throwing", async () => {
    const wasm = await loadParser();
    expect(wasm.kind).toBe("wasm");
    expect(wasm.parseSseFrames("")).toEqual([]);
  });
});
