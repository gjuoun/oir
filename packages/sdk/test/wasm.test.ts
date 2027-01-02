import { describe, expect, test } from "bun:test";
import { readFile } from "node:fs/promises";
import { loadParser, OirClient, TsParser, WasmParser } from "../src/index.ts";
import { recordingFetch, stubResponse } from "./support.ts";

const WASM_PATH = new URL("../wasm/oir_sdk_core.wasm", import.meta.url);

describe("wasm core artifact", () => {
  test("packages/sdk/wasm/oir_sdk_core.wasm exists and is a wasm module", async () => {
    const bytes = new Uint8Array(await readFile(WASM_PATH));
    expect(bytes.length).toBeGreaterThan(1000);
    // \0asm magic
    expect([bytes[0], bytes[1], bytes[2], bytes[3]]).toEqual([0x00, 0x61, 0x73, 0x6d]);
    const module = await WebAssembly.compile(bytes);
    expect(WebAssembly.Module.imports(module)).toEqual([]);
    const names = WebAssembly.Module.exports(module).map((e) => e.name);
    for (const required of [
      "memory",
      "oir_alloc",
      "oir_free",
      "oir_parse_sse",
      "oir_parse_event",
      "oir_parse_json",
    ]) {
      expect(names).toContain(required);
    }
  });

  test("default loader instantiates the committed wasm artifact (parserKind wasm)", async () => {
    const parser = await loadParser();
    expect(parser).toBeInstanceOf(WasmParser);
    expect(parser.kind).toBe("wasm");
    const frames = parser.parseSseFrames('id: 1\nevent: X\ndata: {"session_id":"s1","seq":2}\n\n');
    expect(frames).toEqual([{ id: "1", event: "X", data: '{"session_id":"s1","seq":2}' }]);
    const ev = parser.toStreamEvent(frames[0]);
    expect(ev.id).toBe("1");
    expect(ev.globalId).toBe(1);
    expect(ev.sessionId).toBe("s1");
    expect(ev.seq).toBe(2);
  });

  test("OirClient default parserKind is wasm after ready()", async () => {
    const client = new OirClient({ baseUrl: "http://127.0.0.1:8787" });
    expect(client.parserKind).toBe("ts");
    expect(await client.ready()).toBe("wasm");
    expect(client.parserKind).toBe("wasm");
  });

  test("injected bytes and injected url+fetch instantiate wasm", async () => {
    const bytes = new Uint8Array(await readFile(WASM_PATH));
    const byBytes = await loadParser({ bytes });
    expect(byBytes.kind).toBe("wasm");
    let fetchedUrl = "";
    const byUrl = await loadParser({
      url: "https://example.invalid/oir_sdk_core.wasm",
      fetch: async (url) => {
        fetchedUrl = url;
        return bytes;
      },
    });
    expect(byUrl.kind).toBe("wasm");
    expect(fetchedUrl).toBe("https://example.invalid/oir_sdk_core.wasm");
    const body = 'id: 5\nevent: X\ndata: {"session_id":"s1","seq":1}\n\n';
    expect(byUrl.parseSseFrames(body)).toEqual(byBytes.parseSseFrames(body));
  });

  test("wasm parseJsonPayload matches TS value-or-raw-string", async () => {
    const wasm = await loadParser();
    const ts = new TsParser();
    for (const input of ['{"a":1}', "[1,2]", '"quoted"', "plain text", "", "null"]) {
      expect(wasm.parseJsonPayload(input)).toEqual(ts.parseJsonPayload(input));
    }
  });
});

describe("TS fallback when wasm cannot load", () => {
  const body =
    'id: 41\nevent: TEXT_MESSAGE_CONTENT\ndata: {"contentDelta":"hello"}\n\n: heartbeat\n\nid: 42\ndata: {"session_id":"s1","seq":2}\n\n';

  test("wasm disabled -> parserKind ts, identical frames", async () => {
    const wasm = await loadParser();
    const ts = await loadParser({ disabled: true });
    expect(ts).toBeInstanceOf(TsParser);
    expect(ts.kind).toBe("ts");
    expect(ts.parseSseFrames(body)).toEqual(wasm.parseSseFrames(body));
    for (const frame of ts.parseSseFrames(body)) {
      expect(ts.toStreamEvent(frame)).toEqual(wasm.toStreamEvent(frame));
    }
  });

  test("broken wasm bytes -> parserKind ts, identical frames", async () => {
    const wasm = await loadParser();
    const ts = await loadParser({ bytes: new Uint8Array([0, 1, 2, 3, 4, 5, 6, 7]) });
    expect(ts.kind).toBe("ts");
    expect(ts.parseSseFrames(body)).toEqual(wasm.parseSseFrames(body));
  });

  test("wasm url fetch failure -> parserKind ts", async () => {
    const ts = await loadParser({
      url: "https://example.invalid/oir_sdk_core.wasm",
      fetch: async () => {
        throw new Error("offline");
      },
    });
    expect(ts.kind).toBe("ts");
  });

  test("OirClient with broken wasm bytes still streams identical events", async () => {
    const chunks = [body, 'id: 43\ndata: {"trunc'];
    const makeClient = (wasm: { bytes?: Uint8Array } | { disabled: boolean }) =>
      new OirClient({
        baseUrl: "http://127.0.0.1:8787",
        fetch: recordingFetch(() => stubResponse({ chunks })),
        wasm,
      });
    const wasmClient = makeClient({});
    const tsClient = makeClient({ bytes: new Uint8Array([1, 2, 3]) });
    expect(await wasmClient.ready()).toBe("wasm");
    expect(await tsClient.ready()).toBe("ts");
    const collect = async (iterable: AsyncIterable<unknown>) => {
      const out: unknown[] = [];
      for await (const ev of iterable) out.push(ev);
      return out;
    };
    const a = await collect(wasmClient.events.subscribe());
    const b = await collect(tsClient.events.subscribe());
    expect(a).toEqual(b);
    expect(a.length).toBe(2);
  });
});
