// WASM core loader for packages/sdk/wasm/oir_sdk_core.wasm (built from
// crates/oir-sdk). Default path: read the package-local artifact with a
// dynamic import of node:fs/promises (never a top-level node:fs import).
// Injected bytes/url/fetch are supported; any load or instantiation failure
// falls back to the pure-TS parser with identical output.
import { parseSseFramesTs, toStreamEventTs } from "./sse.ts";
import type { SseFrame, StreamEvent } from "./types.ts";

export type ParserKind = "wasm" | "ts";

export interface WasmFetchResponse {
  ok?: boolean;
  status?: number;
  arrayBuffer?(): Promise<ArrayBuffer>;
  bytes?(): Promise<Uint8Array>;
  text?(): Promise<string>;
}

export type WasmFetchFn = (url: string) => Promise<ArrayBuffer | Uint8Array | WasmFetchResponse>;

export interface WasmOptions {
  /** Force the pure-TS fallback. */
  disabled?: boolean;
  /** Pre-loaded wasm bytes. */
  bytes?: Uint8Array | ArrayBuffer;
  /** URL of the wasm artifact (fetched with `fetch` or the global fetch). */
  url?: string | URL;
  /** Transport used for `url`; defaults to global fetch. */
  fetch?: WasmFetchFn;
}

export interface SdkParser {
  readonly kind: ParserKind;
  parseSseFrames(text: string): SseFrame[];
  toStreamEvent(frame: SseFrame): StreamEvent;
  parseJsonPayload(text: string): unknown;
}

export class TsParser implements SdkParser {
  readonly kind = "ts" as const;
  parseSseFrames(text: string): SseFrame[] {
    return parseSseFramesTs(text);
  }
  toStreamEvent(frame: SseFrame): StreamEvent {
    return toStreamEventTs(frame);
  }
  parseJsonPayload(text: string): unknown {
    try {
      return JSON.parse(text) as unknown;
    } catch {
      return text;
    }
  }
}

interface WasmExports {
  memory: WebAssembly.Memory;
  oir_alloc(len: number): number;
  oir_free(ptr: number, len: number): void;
  oir_parse_sse(input: number, inputLen: number, outLen: number): number;
  oir_parse_event(input: number, inputLen: number, outLen: number): number;
  oir_parse_json(input: number, inputLen: number, outLen: number): number;
}

type ParseExportName = "oir_parse_sse" | "oir_parse_event" | "oir_parse_json";

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function callExport(ex: WasmExports, name: ParseExportName, input: string): unknown {
  const inputBytes = encoder.encode(input);
  const inputPtr = ex.oir_alloc(inputBytes.length);
  const outLenPtr = ex.oir_alloc(4);
  try {
    if (inputBytes.length > 0) {
      new Uint8Array(ex.memory.buffer, inputPtr, inputBytes.length).set(inputBytes);
    }
    const outPtr = ex[name](inputPtr, inputBytes.length, outLenPtr);
    if (outPtr === 0) throw new Error(`${name} returned null`);
    const outLen = new DataView(ex.memory.buffer).getUint32(outLenPtr, true);
    const outBytes = new Uint8Array(ex.memory.buffer, outPtr, outLen).slice();
    ex.oir_free(outPtr, outLen);
    const value = JSON.parse(decoder.decode(outBytes)) as unknown;
    if (
      value &&
      typeof value === "object" &&
      !Array.isArray(value) &&
      typeof (value as { error?: unknown }).error === "string"
    ) {
      throw new Error((value as { error: string }).error);
    }
    return value;
  } finally {
    ex.oir_free(inputPtr, inputBytes.length);
    ex.oir_free(outLenPtr, 4);
  }
}

export class WasmParser implements SdkParser {
  readonly kind = "wasm" as const;
  private readonly ex: WasmExports;
  constructor(ex: WasmExports) {
    this.ex = ex;
  }
  parseSseFrames(text: string): SseFrame[] {
    const value = callExport(this.ex, "oir_parse_sse", text);
    if (!Array.isArray(value)) throw new Error("unexpected wasm sse result");
    return value as SseFrame[];
  }
  toStreamEvent(frame: SseFrame): StreamEvent {
    const value = callExport(this.ex, "oir_parse_event", JSON.stringify(frame));
    if (!value || typeof value !== "object" || Array.isArray(value)) {
      throw new Error("unexpected wasm event result");
    }
    return value as StreamEvent;
  }
  parseJsonPayload(text: string): unknown {
    return callExport(this.ex, "oir_parse_json", text);
  }
}

async function readDefaultWasmBytes(): Promise<Uint8Array> {
  const url = new URL("../wasm/oir_sdk_core.wasm", import.meta.url);
  const fs = (await import("node:fs/promises")) as {
    readFile(path: URL): Promise<Uint8Array>;
  };
  return new Uint8Array(await fs.readFile(url));
}

async function loadWasmBytes(opts: WasmOptions): Promise<Uint8Array | ArrayBuffer> {
  if (opts.bytes !== undefined) return opts.bytes;
  if (opts.url !== undefined) {
    const fetchFn: WasmFetchFn = opts.fetch ?? ((url) => fetch(url));
    const result = await fetchFn(String(opts.url));
    if (result instanceof Uint8Array || result instanceof ArrayBuffer) return result;
    if (result.ok === false) throw new Error(`wasm fetch failed (${result.status ?? 0})`);
    if (result.bytes) return result.bytes();
    if (result.arrayBuffer) return result.arrayBuffer();
    throw new Error("wasm fetch response has no bytes");
  }
  return readDefaultWasmBytes();
}

/** Load the wasm parser, or the pure-TS fallback when it cannot load. */
export async function loadParser(opts: WasmOptions = {}): Promise<SdkParser> {
  if (opts.disabled) return new TsParser();
  try {
    const bytes = await loadWasmBytes(opts);
    const result = await WebAssembly.instantiate(bytes, {});
    const ex = result.instance.exports as unknown as WasmExports;
    if (
      typeof ex.oir_parse_sse !== "function" ||
      typeof ex.oir_parse_event !== "function" ||
      typeof ex.oir_parse_json !== "function"
    ) {
      throw new Error("wasm core is missing required exports");
    }
    return new WasmParser(ex);
  } catch {
    return new TsParser();
  }
}
