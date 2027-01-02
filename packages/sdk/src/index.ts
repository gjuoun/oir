// @oir/sdk — TypeScript SDK for the oir loopback observation API.

export {
  DEFAULT_SESSIONS_LIMIT,
  OirClient,
  type OirClientOptions,
  type OirEventsApi,
  type OirSessionsApi,
  type SessionListOptions,
  type SubscribeOptions,
} from "./client.ts";
export {
  BARE_SINCE_SEQ_MESSAGE,
  codeForStatus,
  OirError,
  type OirErrorCode,
  redactToken,
} from "./errors.ts";
export {
  buildStreamRequest,
  decodeChunk,
  normalizeBaseUrl,
  parseSseFramesTs,
  SseParser,
  stripTrailingSlashes,
  toStreamEventTs,
} from "./sse.ts";
export * from "./types.ts";
export {
  loadParser,
  type ParserKind,
  type SdkParser,
  TsParser,
  type WasmFetchFn,
  type WasmFetchResponse,
  type WasmOptions,
  WasmParser,
} from "./wasm.ts";

import type { SseFrame } from "./types.ts";
import type { ParserKind } from "./wasm.ts";
import { loadParser, type WasmOptions } from "./wasm.ts";

/** Parse a whole SSE body with the wasm core (or TS fallback), reporting which ran. */
export async function parseSse(
  text: string,
  opts?: WasmOptions,
): Promise<{ parserKind: ParserKind; frames: SseFrame[] }> {
  const parser = await loadParser(opts);
  return { parserKind: parser.kind, frames: parser.parseSseFrames(text) };
}
