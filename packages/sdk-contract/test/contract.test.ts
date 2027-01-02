// Contract tests: @oir/sdk against a real oir daemon binary.
import { describe, expect, test } from "bun:test";
import { BARE_SINCE_SEQ_MESSAGE, OirClient, OirError, type StreamEvent } from "@oir/sdk";
import { expectOirError, takeEvents, withContract } from "./support.ts";

const EXPECTED_VERSION = "0.0.16";

function nextWithDeadline(
  iterator: AsyncIterator<StreamEvent>,
  label: string,
  timeoutMs: number,
): Promise<IteratorResult<StreamEvent>> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(
      () => reject(new Error(`timed out after ${timeoutMs}ms waiting for ${label}`)),
      timeoutMs,
    );
  });
  return Promise.race([iterator.next(), timeout]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}

function returnWithDeadline(
  iterator: AsyncIterator<StreamEvent>,
  timeoutMs: number,
): Promise<boolean> {
  const ret = iterator.return;
  if (!ret) throw new Error("iterator has no return()");
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<"timeout">((resolve) => {
    timer = setTimeout(() => resolve("timeout"), timeoutMs);
  });
  return Promise.race([
    ret.call(iterator).then((r): "done" | "incomplete" => (r.done ? "done" : "incomplete")),
    timeout,
  ]).then((outcome) => {
    if (timer !== undefined) clearTimeout(timer);
    return outcome === "done";
  });
}

describe("sdk-contract against real daemon", () => {
  test("sessions.list: default limit, clamp to 1, clamp 5000, invalid -1 -> 400", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract list alpha");
      await h.runPrompt("contract list beta");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });

      const seeded = await client.sessions.list();
      expect(seeded.count).toBe(2);
      expect(seeded.sessions.length).toBe(2);
      const seededIds = seeded.sessions.map((s) => s.id);
      expect(new Set(seededIds).size).toBe(2);

      const clampedToZero = await client.sessions.list({ limit: 0 });
      expect(clampedToZero.count).toBe(1);
      expect(clampedToZero.sessions.length).toBe(1);
      const zeroId = clampedToZero.sessions[0]?.id ?? "";
      expect(seededIds).toContain(zeroId);

      const clampedToMax = await client.sessions.list({ limit: 5000 });
      expect(clampedToMax.count).toBe(seeded.count);
      expect(clampedToMax.sessions.length).toBe(2);

      const err = await expectOirError(() => client.sessions.list({ limit: -1 }));
      expect(err).toBeInstanceOf(OirError);
      expect(err.status).toBe(400);
      expect(err.code).toBe("bad_request");
      expect(err.message).toContain("invalid query");
    });
  }, 30_000);

  test("sessions.jobs: root shapes and 404 unknown session", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract jobs");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });
      const listed = await client.sessions.list();
      expect(listed.count).toBe(1);
      const rootId = listed.sessions[0]?.id ?? "";
      expect(rootId.length).toBeGreaterThan(0);

      const jobs = await client.sessions.jobs(rootId);
      expect(jobs.root_session).toBe(rootId);
      expect(jobs.root?.id).toBe(rootId);
      expect(Array.isArray(jobs.sessions)).toBe(true);
      expect(jobs.sessions[0]?.id).toBe(rootId);
      expect(Array.isArray(jobs.jobs)).toBe(true);
      expect(jobs.jobs.length).toBe(0);
      expect(Array.isArray(jobs.tree)).toBe(true);
      expect(jobs.tree.length).toBe(0);

      const err = await expectOirError(() => client.sessions.jobs("s_nope"));
      expect(err.status).toBe(404);
      expect(err.code).toBe("not_found");
      expect(err.message).toContain("unknown session: s_nope");
    });
  }, 30_000);

  test("events.subscribe: global resume, disconnect resume, per-session, bare sinceSeq", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract sse first");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });

      const firstList = await client.sessions.list();
      expect(firstList.count).toBe(1);
      const first = firstList.sessions[0];
      if (!first) throw new Error("missing seeded session");
      const firstEvents = first.n_events;
      expect(firstEvents).toBeGreaterThan(1);

      const page1 = await takeEvents(
        client.events.subscribe({ resume: { lastEventId: 0 } }),
        firstEvents,
        "first SSE page",
      );
      expect(page1.length).toBe(firstEvents);
      const ids1 = page1.map((ev) => ev.globalId ?? -1);
      for (const id of ids1) expect(id).toBeGreaterThan(0);
      for (let i = 1; i < ids1.length; i += 1) {
        expect(ids1[i] as number).toBeGreaterThan(ids1[i - 1] as number);
      }
      for (const ev of page1) {
        expect(ev.sessionId).toBe(first.id);
        expect(typeof ev.seq).toBe("number");
        expect(ev.event.length).toBeGreaterThan(0);
        const data = ev.data as { session_id?: unknown; seq?: unknown; type?: unknown };
        expect(data.session_id).toBe(first.id);
        expect(typeof data.seq).toBe("number");
        expect(typeof data.type).toBe("string");
      }
      const lastSeenId = ids1[ids1.length - 1] ?? 0;
      expect(lastSeenId).toBeGreaterThan(0);

      await h.runPrompt("contract sse second");
      const secondList = await client.sessions.list();
      expect(secondList.count).toBe(2);
      const second = secondList.sessions.find((s) => s.id !== first.id);
      if (!second) throw new Error("missing second session");
      const newEvents = second.n_events;
      expect(newEvents).toBeGreaterThan(0);

      const resumed = await takeEvents(
        client.events.subscribe({ resume: { lastEventId: lastSeenId } }),
        newEvents,
        "resumed SSE page",
      );
      expect(resumed.length).toBe(newEvents);
      const resumedIds = resumed.map((ev) => ev.globalId ?? -1);
      for (const id of resumedIds) expect(id).toBeGreaterThan(lastSeenId);
      expect(new Set(resumedIds).size).toBe(resumedIds.length);
      for (let i = 1; i < resumedIds.length; i += 1) {
        expect(resumedIds[i] as number).toBeGreaterThan(resumedIds[i - 1] as number);
      }
      expect(resumed.some((ev) => ev.sessionId === second.id)).toBe(true);

      const perSession = await takeEvents(
        client.events.subscribe({ resume: { sessionId: first.id, sinceSeq: 1 } }),
        firstEvents - 1,
        "per-session SSE page",
      );
      expect(perSession.length).toBe(firstEvents - 1);
      for (const ev of perSession) {
        expect(ev.sessionId).toBe(first.id);
        expect(ev.seq as number).toBeGreaterThan(1);
      }
      const seqs = perSession.map((ev) => ev.seq ?? -1);
      for (let i = 1; i < seqs.length; i += 1) {
        expect(seqs[i] as number).toBeGreaterThan(seqs[i - 1] as number);
      }

      let caught: unknown;
      try {
        client.events.subscribe({ resume: { sinceSeq: 5 } });
      } catch (e) {
        caught = e;
      }
      expect(caught).toBeInstanceOf(OirError);
      const bareErr = caught as OirError;
      expect(bareErr.status).toBe(400);
      expect(bareErr.code).toBe("invalid");
      expect(bareErr.message).toBe(BARE_SINCE_SEQ_MESSAGE);

      const raw = await fetch(`${daemon.baseUrl}/api/stream?since_seq=5`, {
        headers: { Authorization: `Bearer ${daemon.token}` },
      });
      expect(raw.status).toBe(400);
      const rawBody = (await raw.json()) as { error?: unknown };
      expect(rawBody.error).toBe(BARE_SINCE_SEQ_MESSAGE);
    });
  }, 60_000);

  test("health/version match oir --version and auth/404 error paths", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract health");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });

      const cli = await h.runOir(["--version"]);
      expect(cli.exitCode).toBe(0);
      const cliLine = cli.stdout.trim();
      expect(cliLine.startsWith("oir ")).toBe(true);
      const suffix = cliLine.slice("oir ".length);
      expect(suffix).toBe(EXPECTED_VERSION);

      const health = await client.health();
      expect(health).toEqual({ status: "ok", version: suffix });
      const version = await client.version();
      expect(version).toEqual({ version: suffix });

      const noToken = new OirClient({ baseUrl: daemon.baseUrl });
      const healthNoToken = await expectOirError(() => noToken.health());
      expect(healthNoToken.status).toBe(401);
      expect(healthNoToken.code).toBe("unauthorized");
      const listNoToken = await expectOirError(() => noToken.sessions.list());
      expect(listNoToken.status).toBe(401);
      expect(listNoToken.code).toBe("unauthorized");

      const wrongToken = new OirClient({ baseUrl: daemon.baseUrl, token: "wrong-token" });
      const healthWrong = await expectOirError(() => wrongToken.health());
      expect(healthWrong.status).toBe(401);
      expect(healthWrong.code).toBe("unauthorized");
      const listWrong = await expectOirError(() => wrongToken.sessions.list());
      expect(listWrong.status).toBe(401);
      expect(listWrong.code).toBe("unauthorized");

      const wrongId = await expectOirError(() => client.sessions.jobs("s_nope"));
      expect(wrongId.status).toBe(404);
      expect(wrongId.code).toBe("not_found");
      expect(wrongId.message).toContain("unknown session: s_nope");
    });
  }, 30_000);

  test("events.subscribe: mid-stream break/return cancels < 1000ms, resume continues without gap", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract sse cancel seed");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });

      const firstList = await client.sessions.list();
      expect(firstList.count).toBe(1);
      const first = firstList.sessions[0];
      if (!first) throw new Error("missing seeded session");
      const firstEvents = first.n_events;
      expect(firstEvents).toBeGreaterThan(1);

      // Replay every existing event, then call iterator.return() while the SSE
      // stream is live and waiting for new frames (the hanging case).
      const iterator = client.events
        .subscribe({ resume: { lastEventId: 0 } })
        [Symbol.asyncIterator]();
      let lastSeenId = 0;
      let consumed = 0;
      while (consumed < firstEvents) {
        const next = await nextWithDeadline(iterator, "cancel seed replay", 8000);
        if (next.done) break;
        consumed += 1;
        lastSeenId = next.value.globalId ?? lastSeenId;
      }
      expect(consumed).toBe(firstEvents);
      expect(lastSeenId).toBeGreaterThan(0);

      const returnStart = Date.now();
      const returned = await returnWithDeadline(iterator, 1000);
      const returnMs = Date.now() - returnStart;
      expect(returned).toBe(true);
      expect(returnMs).toBeLessThan(1000);

      // for-await break on a live SSE stream also completes < 1000ms.
      let broken = 0;
      let breakStart = Date.now();
      for await (const ev of client.events.subscribe({ resume: { lastEventId: 0 } })) {
        expect(ev.globalId ?? -1).toBeGreaterThan(0);
        broken += 1;
        breakStart = Date.now();
        break;
      }
      const breakMs = Date.now() - breakStart;
      expect(broken).toBe(1);
      expect(breakMs).toBeLessThan(1000);

      // External AbortSignal on a live SSE stream settles the pending next().
      const abortController = new AbortController();
      const abortIterator = client.events
        .subscribe({ resume: { lastEventId: 0 }, signal: abortController.signal })
        [Symbol.asyncIterator]();
      const firstEv = await nextWithDeadline(abortIterator, "abort seed event", 8000);
      expect(firstEv.done).toBe(false);
      const abortStart = Date.now();
      abortController.abort();
      const afterAbort = await nextWithDeadline(abortIterator, "next after abort", 1000);
      expect(afterAbort.done).toBe(true);
      expect(Date.now() - abortStart).toBeLessThan(1000);
      await returnWithDeadline(abortIterator, 1000);

      // A new prompt creates new events; resuming from the cancelled cursor
      // must deliver every new event with no gap.
      await h.runPrompt("contract sse cancel second");
      const secondList = await client.sessions.list();
      expect(secondList.count).toBe(2);
      const second = secondList.sessions.find((s) => s.id !== first.id);
      if (!second) throw new Error("missing second session");
      const newEvents = second.n_events;
      expect(newEvents).toBeGreaterThan(0);

      const resumed = await takeEvents(
        client.events.subscribe({ resume: { lastEventId: lastSeenId } }),
        newEvents,
        "resumed SSE page after cancel",
      );
      expect(resumed.length).toBe(newEvents);
      const ids = resumed.map((ev) => ev.globalId ?? -1);
      for (const id of ids) expect(id).toBeGreaterThan(lastSeenId);
      for (let i = 1; i < ids.length; i += 1) {
        expect(ids[i] as number).toBeGreaterThan(ids[i - 1] as number);
      }
      const secondSeqs = resumed
        .filter((ev) => ev.sessionId === second.id)
        .map((ev) => ev.seq ?? -1);
      expect(secondSeqs.length).toBe(newEvents);
      expect(secondSeqs).toEqual(Array.from({ length: newEvents }, (_, i) => i + 1));
    });
  }, 60_000);

  test("default wasm parser path is active in the real-daemon run", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract wasm");
      const daemon = await h.daemon();
      const client = new OirClient({ baseUrl: daemon.baseUrl, token: daemon.token });
      expect(await client.ready()).toBe("wasm");
      expect(client.parserKind).toBe("wasm");
      const health = await client.health();
      expect(health.status).toBe("ok");
    });
  }, 30_000);

  test("raw HTTP: OPTIONS CORS, events shape, unknown session and route 404", async () => {
    await withContract(async (h) => {
      await h.runPrompt("contract raw http");
      const daemon = await h.daemon();
      const auth = { Authorization: `Bearer ${daemon.token}` };
      const listRes = await fetch(`${daemon.baseUrl}/api/sessions`, { headers: auth });
      expect(listRes.status).toBe(200);
      const listBody = (await listRes.json()) as { sessions?: Array<{ id?: unknown }> };
      const sid = String(listBody.sessions?.[0]?.id ?? "");
      expect(sid.length).toBeGreaterThan(0);

      const preflight = await fetch(`${daemon.baseUrl}/api/sessions`, {
        method: "OPTIONS",
        headers: { Origin: "http://127.0.0.1:5173" },
      });
      expect(preflight.status).toBe(204);
      expect(preflight.headers.get("access-control-allow-origin")).toBe("http://127.0.0.1:5173");

      const evRes = await fetch(`${daemon.baseUrl}/api/sessions/${sid}/events?since_seq=0`, {
        headers: auth,
      });
      expect(evRes.status).toBe(200);
      const evBody = (await evRes.json()) as { session_id?: unknown; events?: unknown };
      expect(evBody.session_id).toBe(sid);
      expect(Array.isArray(evBody.events)).toBe(true);
      expect((evBody.events as unknown[]).length).toBeGreaterThan(0);

      const unknown = await fetch(`${daemon.baseUrl}/api/sessions/nope/events`, {
        headers: auth,
      });
      expect(unknown.status).toBe(404);
      expect(await unknown.json()).toEqual({ error: "unknown session: nope" });

      const nope = await fetch(`${daemon.baseUrl}/api/nope`, { headers: auth });
      expect(nope.status).toBe(404);
      expect(await nope.json()).toEqual({ error: "not found" });
    });
  }, 30_000);
});
