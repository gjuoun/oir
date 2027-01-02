import { describe, expect, test } from "bun:test";
import { getEventListeners } from "node:events";
import type { FetchFn, FetchResponseLike, StreamEvent } from "../src/index.ts";
import { OirClient } from "../src/index.ts";

const BASE = "http://127.0.0.1:8787";

function withDeadline<T>(p: Promise<T>, ms: number, label: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`timed out after ${ms}ms waiting for ${label}`)), ms);
  });
  return Promise.race([p, timeout]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}

function tick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

interface HangingStream {
  fetchFn: FetchFn;
  calls: Array<{ url: string; signal?: AbortSignal; headers: Record<string, string> }>;
  cancelCalls: () => number;
  readStarted: Promise<void>;
}

/** Fetch stub whose body reader.read() never resolves; cancel only records. */
function hangingStreamFetch(): HangingStream {
  const calls: HangingStream["calls"] = [];
  let cancelCalls = 0;
  let started!: () => void;
  const readStarted = new Promise<void>((resolve) => {
    started = resolve;
  });
  const fetchFn: FetchFn = async (url, init) => {
    calls.push({ url, signal: init?.signal, headers: { ...(init?.headers ?? {}) } });
    return {
      ok: true,
      status: 200,
      statusText: "OK",
      async text() {
        return "";
      },
      async json() {
        return {};
      },
      body: {
        getReader() {
          return {
            read() {
              started();
              return new Promise<{ done: boolean; value?: unknown }>(() => {});
            },
            async cancel() {
              cancelCalls += 1;
            },
          };
        },
      },
    };
  };
  return { fetchFn, calls, cancelCalls: () => cancelCalls, readStarted };
}

interface QueuedStream {
  fetchFn: FetchFn;
  calls: Array<{ url: string; signal?: AbortSignal; headers: Record<string, string> }>;
  cancelCalls: () => number;
}

/** Fetch stub that emits the given chunks, then hangs waiting for more data. */
function queuedStreamFetch(chunks: string[]): QueuedStream {
  const calls: QueuedStream["calls"] = [];
  const encoder = new TextEncoder();
  let cancelCalls = 0;
  let cursor = 0;
  const fetchFn: FetchFn = async (url, init) => {
    calls.push({ url, signal: init?.signal, headers: { ...(init?.headers ?? {}) } });
    let idx = 0;
    return {
      ok: true,
      status: 200,
      statusText: "OK",
      async text() {
        return "";
      },
      async json() {
        return {};
      },
      body: {
        getReader() {
          return {
            async read() {
              if (idx < chunks.length) {
                const chunk = chunks[idx];
                idx += 1;
                cursor += 1;
                return { done: false, value: encoder.encode(chunk ?? "") };
              }
              return new Promise<{ done: boolean; value?: unknown }>(() => {});
            },
            async cancel() {
              cancelCalls += 1;
            },
          };
        },
      },
    };
  };
  void cursor;
  return { fetchFn, calls, cancelCalls: () => cancelCalls };
}

describe("events.subscribe cancellation semantics", () => {
  test("hanging reader: iterator.return() after a pending next() settles < 1000ms, cancels reader, aborts fetch", async () => {
    const h = hangingStreamFetch();
    const client = new OirClient({ baseUrl: BASE, fetch: h.fetchFn });
    const iterator = client.events.subscribe()[Symbol.asyncIterator]();
    const pendingNext = iterator.next();
    await h.readStarted;

    const t0 = Date.now();
    const [returned, nextResult] = await withDeadline(
      Promise.all([iterator.return!(), pendingNext] as const),
      1000,
      "iterator.return + pending next on hanging reader",
    );
    const elapsed = Date.now() - t0;

    expect(returned?.done).toBe(true);
    expect(nextResult.done).toBe(true);
    expect(elapsed).toBeLessThan(1000);
    await tick();
    expect(h.cancelCalls()).toBeGreaterThanOrEqual(1);
    expect(h.calls.length).toBe(1);
    expect(h.calls[0]?.signal).toBeInstanceOf(AbortSignal);
    expect(h.calls[0]?.signal?.aborted).toBe(true);
  });

  test("Promise.race then iterator.return() does not hang and cancels within 1000ms", async () => {
    const h = hangingStreamFetch();
    const client = new OirClient({ baseUrl: BASE, fetch: h.fetchFn });
    const iterator = client.events.subscribe()[Symbol.asyncIterator]();
    const raced = await Promise.race([
      iterator.next().then((r) => ({ kind: "event" as const, r })),
      tick().then(() => ({ kind: "idle" as const })),
    ]);
    expect(raced.kind).toBe("idle");
    await h.readStarted;

    const t0 = Date.now();
    const ret = await withDeadline(iterator.return!(), 1000, "return after Promise.race");
    expect(ret.done).toBe(true);
    expect(Date.now() - t0).toBeLessThan(1000);
    await tick();
    expect(h.cancelCalls()).toBeGreaterThanOrEqual(1);
    expect(h.calls[0]?.signal?.aborted).toBe(true);
  });

  test("external AbortSignal cancels a pending next() within 1000ms (reader.cancel + fetch abort)", async () => {
    const h = hangingStreamFetch();
    const client = new OirClient({ baseUrl: BASE, fetch: h.fetchFn });
    const controller = new AbortController();
    const iterator = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const pending = iterator.next();
    await h.readStarted;

    const t0 = Date.now();
    controller.abort();
    const result = await withDeadline(pending, 1000, "pending next after external abort");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    await tick();
    expect(h.cancelCalls()).toBeGreaterThanOrEqual(1);
    expect(h.calls.length).toBe(1);
    expect(h.calls[0]?.signal?.aborted).toBe(true);
  });

  test("external AbortSignal aborts a hanging fetch init within 1000ms", async () => {
    let fetchSignal: AbortSignal | undefined;
    let started!: () => void;
    const fetchStarted = new Promise<void>((resolve) => {
      started = resolve;
    });
    const fetchFn: FetchFn = (_url, init) => {
      fetchSignal = init?.signal;
      started();
      return new Promise<FetchResponseLike>(() => {});
    };
    const client = new OirClient({ baseUrl: BASE, fetch: fetchFn });
    const controller = new AbortController();
    const iterator = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const pending = iterator.next();
    await fetchStarted;

    const t0 = Date.now();
    controller.abort();
    const result = await withDeadline(pending, 1000, "next after abort during fetch");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    expect(fetchSignal?.aborted).toBe(true);
  });

  test("pre-aborted AbortSignal ends iteration without issuing a fetch", async () => {
    const h = hangingStreamFetch();
    const client = new OirClient({ baseUrl: BASE, fetch: h.fetchFn });
    const controller = new AbortController();
    controller.abort();
    const iterator = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const t0 = Date.now();
    const result = await withDeadline(iterator.next(), 1000, "pre-aborted next");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    expect(h.calls.length).toBe(0);
    expect(h.cancelCalls()).toBe(0);
  });

  test("for-await break on a live stream completes < 1000ms and cancels reader/fetch", async () => {
    const chunks = ['id: 1\nevent: X\ndata: {"session_id":"s1","seq":1}\n\n'];
    const stream = queuedStreamFetch(chunks);
    const client = new OirClient({ baseUrl: BASE, fetch: stream.fetchFn });
    const seen: StreamEvent[] = [];
    let t0 = 0;
    for await (const ev of client.events.subscribe()) {
      seen.push(ev);
      t0 = Date.now();
      break;
    }
    const breakMs = Date.now() - t0;
    expect(seen.length).toBe(1);
    expect(seen[0]?.id).toBe("1");
    expect(seen[0]?.sessionId).toBe("s1");
    expect(breakMs).toBeLessThan(1000);
    await tick();
    expect(stream.cancelCalls()).toBeGreaterThanOrEqual(1);
    expect(stream.calls[0]?.signal?.aborted).toBe(true);
  });

  test("repeated cancellation does not leak abort listeners on the external signal", async () => {
    const h = hangingStreamFetch();
    const client = new OirClient({ baseUrl: BASE, fetch: h.fetchFn });
    const controller = new AbortController();
    expect(getEventListeners(controller.signal, "abort").length).toBe(0);

    for (let i = 0; i < 20; i += 1) {
      const iterator = client.events
        .subscribe({ signal: controller.signal })
        [Symbol.asyncIterator]();
      const pending = iterator.next();
      await tick();
      const t0 = Date.now();
      const ret = await withDeadline(iterator.return!(), 1000, `cancel #${i}`);
      const nextResult = await withDeadline(pending, 1000, `pending next #${i}`);
      expect(ret.done).toBe(true);
      expect(nextResult.done).toBe(true);
      expect(Date.now() - t0).toBeLessThan(1000);
      expect(getEventListeners(controller.signal, "abort").length).toBe(0);
    }

    // The shared signal still works after repeated cancellations.
    const last = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const pending = last.next();
    await tick();
    const t0 = Date.now();
    controller.abort();
    const result = await withDeadline(pending, 1000, "abort after repeated cancellations");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    expect(getEventListeners(controller.signal, "abort").length).toBe(0);
  });

  test("hanging custom wasm url parser load: external AbortSignal settles pending next() < 1000ms", async () => {
    let wasmFetchStarted!: () => void;
    const wasmStarted = new Promise<void>((resolve) => {
      wasmFetchStarted = resolve;
    });
    const h = hangingStreamFetch();
    const client = new OirClient({
      baseUrl: BASE,
      fetch: h.fetchFn,
      wasm: {
        url: "http://127.0.0.1:9/hang.wasm",
        fetch: () => {
          wasmFetchStarted();
          return new Promise<Uint8Array>(() => {});
        },
      },
    });
    const controller = new AbortController();
    const iterator = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const pending = iterator.next();
    await wasmStarted;
    expect(getEventListeners(controller.signal, "abort").length).toBe(1);

    const t0 = Date.now();
    controller.abort();
    const result = await withDeadline(pending, 1000, "pending next after abort during parser load");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    // The stream fetch must never have been issued while the parser hung.
    expect(h.calls.length).toBe(0);
    expect(getEventListeners(controller.signal, "abort").length).toBe(0);
  });

  test("hanging custom wasm url parser load: iterator.return() settles < 1000ms", async () => {
    let wasmFetchStarted!: () => void;
    const wasmStarted = new Promise<void>((resolve) => {
      wasmFetchStarted = resolve;
    });
    const h = hangingStreamFetch();
    const client = new OirClient({
      baseUrl: BASE,
      fetch: h.fetchFn,
      wasm: {
        url: "http://127.0.0.1:9/hang.wasm",
        fetch: () => {
          wasmFetchStarted();
          return new Promise<Uint8Array>(() => {});
        },
      },
    });
    const iterator = client.events.subscribe()[Symbol.asyncIterator]();
    const pending = iterator.next();
    await wasmStarted;

    const t0 = Date.now();
    const [returned, nextResult] = await withDeadline(
      Promise.all([iterator.return!(), pending] as const),
      1000,
      "iterator.return + pending next on hanging parser load",
    );
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(returned?.done).toBe(true);
    expect(nextResult.done).toBe(true);
    expect(h.calls.length).toBe(0);
  });

  test("hanging error response text(): AbortSignal settles pending next() < 1000ms", async () => {
    let textStarted!: () => void;
    const textReading = new Promise<void>((resolve) => {
      textStarted = resolve;
    });
    let fetchSignal: AbortSignal | undefined;
    const fetchFn: FetchFn = async (_url, init) => {
      fetchSignal = init?.signal;
      return {
        ok: false,
        status: 500,
        statusText: "Internal Server Error",
        text() {
          textStarted();
          return new Promise<string>(() => {});
        },
        async json() {
          return {};
        },
        body: {
          getReader() {
            return {
              read() {
                return new Promise<{ done: boolean; value?: unknown }>(() => {});
              },
              async cancel() {},
            };
          },
        },
      };
    };
    const client = new OirClient({
      baseUrl: BASE,
      fetch: fetchFn,
      wasm: { disabled: true },
    });
    const controller = new AbortController();
    const iterator = client.events.subscribe({ signal: controller.signal })[Symbol.asyncIterator]();
    const pending = iterator.next();
    await textReading;

    const t0 = Date.now();
    controller.abort();
    const result = await withDeadline(pending, 1000, "pending next after abort during error text");
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(result.done).toBe(true);
    expect(fetchSignal?.aborted).toBe(true);
  });

  test("resume by lastEventId continues without a gap after cancellation", async () => {
    const firstChunks = [
      'id: 10\nevent: X\ndata: {"session_id":"s1","seq":1}\n\nid: 11\nevent: X\ndata: {"session_id":"s1","seq":2}\n\n',
    ];
    const first = queuedStreamFetch(firstChunks);
    const client = new OirClient({ baseUrl: BASE, fetch: first.fetchFn });
    let lastSeen: number | undefined;
    let t0 = 0;
    for await (const ev of client.events.subscribe()) {
      lastSeen = ev.globalId;
      t0 = Date.now();
      break;
    }
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(lastSeen).toBe(10);
    await tick();
    expect(first.cancelCalls()).toBeGreaterThanOrEqual(1);
    expect(first.calls[0]?.signal?.aborted).toBe(true);

    const resumeChunks = [
      'id: 11\nevent: X\ndata: {"session_id":"s1","seq":2}\n\n',
      'id: 12\nevent: X\ndata: {"session_id":"s2","seq":1}\n\n',
    ];
    const resumed = queuedStreamFetch(resumeChunks);
    const resumeClient = new OirClient({ baseUrl: BASE, fetch: resumed.fetchFn });
    const iterator = resumeClient.events
      .subscribe({ resume: { lastEventId: lastSeen } })
      [Symbol.asyncIterator]();
    const e11 = await withDeadline(iterator.next(), 1000, "resumed event 11");
    const e12 = await withDeadline(iterator.next(), 1000, "resumed event 12");
    expect(e11.done).toBe(false);
    expect(e12.done).toBe(false);
    if (e11.done || e12.done) throw new Error("expected resumed events");
    expect(e11.value.globalId).toBe(11);
    expect(e12.value.globalId).toBe(12);
    expect(e12.value.sessionId).toBe("s2");
    await withDeadline(iterator.return!(), 1000, "resumed iterator return");
    expect(resumed.calls.length).toBe(1);
    expect(resumed.calls[0]?.url).toBe(`${BASE}/api/stream?since_id=10`);
    expect(resumed.calls[0]?.headers["Last-Event-ID"]).toBe("10");
    expect(resumed.calls[0]?.signal?.aborted).toBe(true);
  });
});
