// Contract tests: @oir/sdk against a real oir daemon binary.
import { describe, expect, test } from "bun:test";
import { BARE_SINCE_SEQ_MESSAGE, OirClient, OirError } from "@oir/sdk";
import { expectOirError, takeEvents, withContract } from "./support.ts";

const EXPECTED_VERSION = "0.0.16";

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
});
