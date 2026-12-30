// team-b canonical bench: bun + bun:sqlite only, no npm deps.
// Build: fresh DB under os.tmpdir() via schema.sql (import.meta.dir), seeded
// PRNG, 100 sessions / 20,000 events (~4 KiB payloads). Load mirrors the
// proposed flush: batched BEGIN IMMEDIATE transactions, grouped same-tx
// projection updates (session_stats, jobs). DB deleted at exit.
import { Database } from "bun:sqlite";
import { mkdtempSync, readFileSync, rmSync, statSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const TEAM = "team-b";
const dir = mkdtempSync(join(tmpdir(), `oir-${TEAM}-`));
const dbPath = join(dir, "bench.db");

// Deterministic PRNG (mulberry32).
let state = 0x1862026;
function rnd(): number {
  state |= 0; state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}
const ri = (n: number) => Math.floor(rnd() * n);
const pick = <T,>(a: readonly T[]): T => a[ri(a.length)];

// ---------- dataset shape ----------
const sid = (i: number) => `s_${String(i).padStart(6, "0")}`;
const ROOTS = 60, CHILDREN = 40;
const childKinds = [
  ...Array.from({ length: 24 }, () => ({ kind: "agent_spawn", agent: "worker" })),
  ...Array.from({ length: 10 }, () => ({ kind: "peer_spawn", agent: "peer:reviewer" })),
  ...Array.from({ length: 6 }, () => ({ kind: "bash_job", agent: "bash" })),
];
type Spec = {
  kind: string; parentIdx: number; depth: number; ts: number;
  tin: number; tout: number; cost: number;
  status: string | null; child: number | null;
  gid: number; parentGid: number | null;
};
const sessions: any[] = [];
for (let i = 0; i < ROOTS; i++)
  sessions.push({ id: sid(i), root: i, parent: null, spawnKind: null, agent: "main",
    name: `session-${i}`, spawnPos: -1, spawnGid: null as number | null, childIdx: -1 });
childKinds.forEach((c, k) => {
  const root = k; // children 0..39 -> roots 0..39, one each
  sessions.push({ id: sid(ROOTS + k), root, parent: sid(root), spawnKind: c.kind,
    agent: c.agent, name: `job-${k}`, spawnPos: -1, spawnGid: null as number | null, childIdx: k });
  sessions[root].spawnPos = 3 + (k % 5); // spawn event sits early in the parent's stream
  sessions[root].spawnKind = c.kind;
  sessions[root].spawnChild = k;
});
const MODELS = ["model-a", "model-b", "model-c"], EFFORTS = ["high", "medium", "low"];
sessions.forEach((s, i) => {
  s.cwd = `/work/proj${i % 5}`; s.title = `Session ${i}`;
  s.model = MODELS[i % 3]; s.effort = EFFORTS[i % 3];
  s.created = 1_700_000_000_000_000_000 + i * 1000;
});

// Counts: 3 long roots x 3000 = 9000; remaining 11000 over 97 sessions.
const counts = new Map<string, number>();
sessions.forEach((s) => counts.set(s.id, 113));
for (let i = 3; i < 42; i++) counts.set(sid(i), 114); // 39 extra -> 11000
[0, 1, 2].forEach((i) => counts.set(sid(i), 3000));

// Per-session event specs: linear chain, ~3% branches off a recent earlier event.
const SPAWN_KINDS = new Set(["agent_spawn", "peer_spawn", "bash_job"]);
const STATUSES = ["running", "done", "done", "failed", "killed"];
const bySession = new Map<string, Spec[]>();
for (const s of sessions) {
  const n = counts.get(s.id)!, specs: Spec[] = [];
  for (let idx = 0; idx < n; idx++) {
    let kind: string, status: string | null = null, child: number | null = null;
    if (idx === s.spawnPos) { kind = s.spawnKind; status = pick(STATUSES); child = s.spawnChild; }
    else if (idx === 0) kind = "user";
    else {
      const r = rnd();
      if (r < 0.14) kind = "user";
      else if (r < 0.44) kind = "assistant";
      else if (r < 0.69) kind = "tool_call";
      else if (r < 0.977) kind = "tool_result";
      else { kind = "bash_job"; status = pick(STATUSES); } // ~2.3% sessionless jobs
    }
    let parentIdx = -1;
    if (idx > 0) parentIdx = rnd() < 0.03 ? Math.max(0, idx - 2 - ri(3)) : idx - 1;
    const tin = kind === "assistant" ? ri(900) : kind === "tool_result" ? ri(100) : ri(10);
    const tout = kind === "assistant" ? ri(600) : ri(20);
    specs.push({ kind, parentIdx, depth: parentIdx >= 0 ? specs[parentIdx].depth + 1 : 0,
      ts: 0, tin, tout, cost: (tin + tout) * 2, status, child, gid: 0, parentGid: null });
  }
  bySession.set(s.id, specs);
}
// Interleave sessions (per-session order preserved), assign global ids + ts.
const merged: { s: any; spec: Spec }[] = [];
{
  const ptr = new Map(sessions.map((s) => [s.id, 0]));
  const live = sessions.filter((s) => counts.get(s.id)! > 0);
  let left = 20000;
  while (left > 0) {
    const s = live[ri(live.length)];
    const p = ptr.get(s.id)!;
    if (p >= counts.get(s.id)!) continue;
    ptr.set(s.id, p + 1); merged.push({ s, spec: bySession.get(s.id)![p] }); left--;
  }
}
let gid = 0;
for (const { s, spec } of merged) {
  spec.gid = ++gid;
  spec.ts = 1_700_000_000_000_000_000 + spec.gid * 1_000_000 + ri(1000);
  spec.parentGid = spec.parentIdx >= 0 ? bySession.get(s.id)![spec.parentIdx].gid : null;
  if (spec.child !== null) sessions[ROOTS + spec.child].spawnGid = spec.gid;
}
function payload(spec: Spec): Buffer {
  const target = 4096 + ((spec.gid * 37) % 401) - 200; // 3896..4296 (+/-5%)
  const pre = `{"seq":${spec.gid},"kind":"${spec.kind}"${spec.status ? `,"status":"${spec.status}"` : ""},"data":"`;
  const suf = `"}`;
  return Buffer.from(pre + "p".repeat(Math.max(0, target - pre.length - suf.length)) + suf);
}

// ---------- build DB ----------
const db = new Database(dbPath, { create: true });
db.exec(readFileSync(join(import.meta.dir, "schema.sql"), "utf8"));
const tLoad0 = performance.now();

db.exec("BEGIN IMMEDIATE");
const insSession = db.query(`INSERT INTO sessions(id,created_ns,cwd,title,parent_session,root_session,spawn_event,agent,name,model,effort)
  VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)`);
const insStats = db.query(`INSERT INTO session_stats(session_id,updated_ns) VALUES (?1,?2)`);
for (const s of sessions) {
  insSession.run(s.id, s.created, s.cwd, s.title, s.parent, s.root === null ? s.id : sid(s.root),
    s.spawnGid, s.agent, s.name, s.model, s.effort);
  insStats.run(s.id, s.created);
}
db.exec("COMMIT");

// Batched flush mirror: events -> grouped stats -> bump pre-existing jobs ->
// insert new jobs, all in one BEGIN IMMEDIATE per 500 events.
const insEvent = db.query(`INSERT INTO events(id,session_id,parent_id,depth,ts_ns,kind,job_status,tokens_in,tokens_out,cost_micros,tainted,payload)
  VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0,?11)`);
const updStats = db.query(`UPDATE session_stats SET n_events=n_events+?1, tokens_in_total=tokens_in_total+?2,
  tokens_out_total=tokens_out_total+?3, cost_micros_total=cost_micros_total+?4,
  updated_ns=MAX(updated_ns,?5), last_id=?6, head_id=?6, head_depth=?7 WHERE session_id=?8`);
const bumpJob = db.query(`UPDATE jobs SET n_events=n_events+?1, updated_ns=MAX(updated_ns,?2) WHERE session_id=?3`);
const insJob = db.query(`INSERT INTO jobs(spawn_event_id,root_session,parent_session,session_id,kind,agent,name,status,created_ns,updated_ns,ended_ns,n_events)
  VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)`);
const getStatsN = db.query(`SELECT n_events FROM session_stats WHERE session_id=?1`);

const BATCH = 500;
for (let off = 0; off < merged.length; off += BATCH) {
  const batch = merged.slice(off, off + BATCH);
  db.exec("BEGIN IMMEDIATE");
  try {
    const agg = new Map<string, any>(), jobSpecs: any[] = [];
    for (const { s, spec } of batch) {
      insEvent.run(spec.gid, s.id, spec.parentGid, spec.depth, spec.ts, spec.kind,
        spec.status, spec.tin, spec.tout, spec.cost, payload(spec));
      const a = agg.get(s.id) ?? { cnt: 0, tin: 0, tout: 0, cost: 0, maxTs: 0, lastId: 0, lastDepth: 0 };
      a.cnt++; a.tin += spec.tin; a.tout += spec.tout; a.cost += spec.cost;
      a.maxTs = Math.max(a.maxTs, spec.ts); a.lastId = spec.gid; a.lastDepth = spec.depth;
      agg.set(s.id, a);
      if (SPAWN_KINDS.has(spec.kind)) jobSpecs.push({ s, spec });
    }
    for (const [id, a] of agg)
      updStats.run(a.cnt, a.tin, a.tout, a.cost, a.maxTs, a.lastId, a.lastDepth, id);
    const newJobSessions = new Set(jobSpecs.filter((j) => j.spec.child !== null)
      .map((j) => sessions[ROOTS + j.spec.child].id));
    for (const [id, a] of agg) if (!newJobSessions.has(id)) bumpJob.run(a.cnt, a.maxTs, id);
    for (const { s, spec } of jobSpecs) {
      const childSid = spec.child !== null ? sessions[ROOTS + spec.child].id : null;
      const nEvents = childSid ? (getStatsN.get(childSid) as any).n_events : 1;
      insJob.run(spec.gid, sid(s.root), s.id, childSid, spec.kind,
        spec.child !== null ? sessions[ROOTS + spec.child].agent : "bash",
        spec.child !== null ? sessions[ROOTS + spec.child].name : "",
        spec.status ?? "running", spec.ts, spec.ts,
        spec.status === "running" ? null : spec.ts, nEvents);
    }
    db.exec("COMMIT");
  } catch (e) { db.exec("ROLLBACK"); throw e; }
}
const loadMs = performance.now() - tLoad0;
db.exec("PRAGMA wal_checkpoint(TRUNCATE)");

// ---------- queries (identical semantics to proposal.md S3) ----------
const longest = db.query(`SELECT session_id FROM session_stats ORDER BY n_events DESC, session_id ASC LIMIT 1`)
  .get() as any;
const headId = db.query(`SELECT head_id FROM session_stats WHERE session_id=?1`).get(longest.session_id) as any;
// Global SSE cursor: the id of the 15000th event in insertion order. In
// production this arrives as Last-Event-ID; resolving it once here keeps the
// timed Q4 a pure PK range scan (the OFFSET probe itself is covered in Q2).
const globalCursor = db.query(`SELECT id FROM events ORDER BY id LIMIT 1 OFFSET 14999`).get() as any;
const QUERIES: { name: string; sql: string; params: any[] }[] = [
  { name: "Q1 session_list", params: [], sql: `
    SELECT s.id, s.title, st.n_events, st.updated_ns, st.tokens_in_total, st.tokens_out_total,
           s.parent_session, s.spawn_event, s.agent, s.name, s.model, s.effort, st.head_id AS head
    FROM session_stats st JOIN sessions s ON s.id = st.session_id
    ORDER BY st.updated_ns DESC, st.session_id DESC LIMIT 50` },
  { name: "Q2 event_page", params: [longest.session_id], sql: `
    SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
    WHERE session_id = ?1 AND id > (SELECT id FROM events WHERE session_id = ?1
                                    ORDER BY id LIMIT 1 OFFSET 999)
    ORDER BY id LIMIT 100` },
  { name: "Q3 since_resume", params: [longest.session_id], sql: `
    SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
    WHERE session_id = ?1 AND id > (SELECT id FROM events WHERE session_id = ?1
                                    ORDER BY id LIMIT 1 OFFSET 9)
    ORDER BY id LIMIT 500` },
  { name: "Q4 stream_since", params: [globalCursor.id], sql: `
    SELECT id, session_id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
    WHERE id > ?1 ORDER BY id LIMIT 500` },
  { name: "Q5 path", params: [headId.head_id], sql: `
    WITH RECURSIVE path(id) AS (
      SELECT id FROM events WHERE id = ?1
      UNION ALL
      SELECT e.parent_id FROM events e JOIN path p ON e.id = p.id WHERE e.parent_id IS NOT NULL
    )
    SELECT e.id, e.parent_id, e.session_id, e.ts_ns, e.kind, e.tokens_in, e.tokens_out, e.payload
    FROM events e JOIN path p ON e.id = p.id ORDER BY e.depth ASC` },
  { name: "Q6 job_tree", params: [sid(0)], sql: `
    SELECT COALESCE(session_id, 'job:' || spawn_event_id) AS id, kind, status, agent,
           spawn_event_id AS spawn_event, created_ns, updated_ns, n_events
    FROM jobs WHERE root_session = ?1 ORDER BY created_ns, spawn_event_id` },
];

function median(v: number[]): number { const a = [...v].sort((x, y) => x - y); return a[a.length >> 1]; }
function p95(v: number[]): number { const a = [...v].sort((x, y) => x - y); return a[Math.min(a.length - 1, Math.ceil(a.length * 0.95) - 1)]; }

const results: { name: string; med: number; p: number; rows: number }[] = [];
for (const q of QUERIES) {
  const stmt = db.query(q.sql);
  stmt.all(...q.params); // warmup
  const times: number[] = []; let rows = 0;
  for (let i = 0; i < 20; i++) {
    const t0 = performance.now(); rows = stmt.all(...q.params).length; times.push(performance.now() - t0);
  }
  results.push({ name: q.name, med: median(times), p: p95(times), rows });
}

// ---------- report ----------
console.log(`load_ms | ${loadMs.toFixed(1)}`);
console.log(`query | median_ms | p95_ms | rows`);
for (const r of results) console.log(`${r.name} | ${r.med.toFixed(3)} | ${r.p.toFixed(3)} | ${r.rows}`);
const pageCount = (db.query(`PRAGMA page_count`).get() as any).page_count;
const pageSize = (db.query(`PRAGMA page_size`).get() as any).page_size;
const mainBytes = statSync(dbPath).size;
const walBytes = existsSync(dbPath + "-wal") ? statSync(dbPath + "-wal").size : 0;
console.log(`DB size: ${mainBytes + walBytes} bytes (page_count*page_size=${pageCount * pageSize}, main=${mainBytes}, wal=${walBytes})`);
for (const q of QUERIES) {
  console.log(`EXPLAIN ${q.name}:`);
  for (const row of db.query(`EXPLAIN QUERY PLAN ${q.sql}`).all(...q.params) as any[])
    console.log(`  ${row.detail}`);
}
db.close();
rmSync(dir, { recursive: true, force: true });
console.log(`RESULT ${TEAM}: ok`);