// bench.ts — team-a canonical bench (OIR-186). bun + bun:sqlite only.
// Builds the canonical dataset (100 sessions / 20,000 events, ~4KB payloads)
// in a fresh temp DB using schema.sql, loading with the proposal's write
// shape: leased ids (one counters UPDATE...RETURNING block),
// per-session seq leases, BATCH=512-event BEGIN IMMEDIATE transactions, and
// one aggregate UPDATE per touched session per transaction.
import { Database } from "bun:sqlite";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const TEAM = "team-a";
const BATCH = 512;
const LEASE_EVENTS = 32768; // one global lease block covers the bench (20,000)
// Per-session first seq lease granted at session creation (proposal sec.2);
// the longest session is ~3,000 events, so one block covers the bench.
const LEASE_SEQ = 4096;

function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const rand = mulberry32(42);
const ri = (n: number) => Math.floor(rand() * n);

const dir = mkdtempSync(join(tmpdir(), "oir186-teama-"));
const dbPath = join(dir, "bench.db");
let db: any;
try {
  db = new Database(dbPath, { create: true });
  db.exec(readFileSync(join(import.meta.dir, "schema.sql"), "utf8"));
  const liveStmts: any[] = [];
  const prep = (sql: string) => { const s = db.prepare(sql); liveStmts.push(s); return s; };

  // ---- dataset shape -------------------------------------------------------
  type Sess = {
    id: string; cwd: string; title: string; name: string; model: string;
    effort: string; agent: string | null; parent: string | null;
    count: number; spawnEvent: number | null; createdNs: number;
  };
  const sessions: Sess[] = [];
  let ts = 1_700_000_000_000_000_000;
  const nextTs = () => (ts += 1_000_000);
  for (let i = 0; i < 60; i++) {
    sessions.push({
      id: `s_root${String(i).padStart(2, "0")}`, cwd: `/work/proj-${i % 6}`,
      title: `root session ${i}`, name: i % 7 === 0 ? `job-${i}` : "",
      model: ["gpt-x", "claude-y", ""][i % 3], effort: ["low", "med", "high"][i % 3],
      agent: null, parent: null, count: 110,
      spawnEvent: null, createdNs: nextTs(),
    });
  }
  sessions[0].count = 3000; sessions[1].count = 3000; sessions[2].count = 3000;
  // short roots get 7000 over 57 sessions (children below get 100 each = 4000):
  // base 100 each (5700) + 1300 spread by shuffled round-robin.
  {
    for (const s of sessions) if (s.count < 1000) s.count = 100;
    const idx = sessions.slice(3).map((_, k) => k + 3);
    for (let i = idx.length - 1; i > 0; i--) { const j = ri(i + 1); [idx[i], idx[j]] = [idx[j], idx[i]]; }
    let left = 7000 - 57 * 100;
    for (let k = 0; left > 0; k = (k + 1) % idx.length) { sessions[idx[k]].count++; left--; }
  }
  const childAgents: string[] = [
    ...Array.from({ length: 24 }, () => "worker"),
    ...Array.from({ length: 10 }, () => "peer:reviewer"),
    ...Array.from({ length: 6 }, () => "bash"),
  ];
  const spawnKindOf = (agent: string) =>
    agent === "bash" ? "bash_job" : agent.startsWith("peer:") ? "peer_spawn" : "agent_spawn";
  // Reserved spawn events: child i hangs off root (i % 10), forced at seq 21,22,...
  const reserved = new Map<string, Map<number, { child: Sess; kind: string }>>();
  childAgents.forEach((agent, i) => {
    const parent = sessions[i % 10];
    const child: Sess = {
      id: `s_child${String(i).padStart(2, "0")}`, cwd: parent.cwd,
      title: `${agent} for ${parent.id}`, name: `child-${i}`,
      model: parent.model, effort: parent.effort, agent,
      parent: parent.id, count: 0, spawnEvent: null, createdNs: nextTs(),
    };
    sessions.push(child);
    const bySeq = reserved.get(parent.id) ?? new Map();
    bySeq.set(21 + bySeq.size, { child, kind: spawnKindOf(agent) });
    reserved.set(parent.id, bySeq);
  });
  for (const s of sessions) if (s.parent) s.count = 100; // 40 children x 100 = 4000; total exactly 20,000

  // ---- load (write-path shape) ---------------------------------------------
  const insSess = prep(
    `INSERT INTO sessions(id,created_ns,updated_ns,cwd,title,agent,name,model,effort,status,
       parent_session,spawn_event,head,head_seq,seq_leased_until)
     VALUES (?,?,?,?,?,?,?,?,?,?,?,NULL,NULL,0,?)`);
  db.exec("BEGIN IMMEDIATE");
  for (const s of sessions) {
    insSess.run(s.id, s.createdNs, s.createdNs, s.cwd, s.title, s.agent || null,
      s.name || null, s.model || null, s.effort || null,
      s.parent ? ["running", "completed", "failed"][ri(3)] : null, s.parent, LEASE_SEQ);
  }
  db.exec("COMMIT");

  // Lease the global id block exactly as proposal sec.2 (one UPDATE...RETURNING).
  const lease = prep(
    "UPDATE counters SET next_value = next_value + ? WHERE name='event_id' RETURNING next_value - ? AS lo"
  ).get(LEASE_EVENTS, LEASE_EVENTS) as any;
  let nextId = Number(lease.lo);

  const insEv = prep(
    `INSERT INTO events(id,session_id,seq,parent_id,depth,ts_ns,kind,status,plugin_id,
       tokens_in,tokens_out,cost_micro,tainted,payload)
     VALUES (?,?,?,?,?,?,?,?,?,?,?,?,0,?)`);
  const updSess = prep(
    `UPDATE sessions SET head=?,head_seq=?,n_events=n_events+?,tokens_in_total=tokens_in_total+?,
       tokens_out_total=tokens_out_total+?,cost_micro_total=cost_micro_total+?,updated_ns=?
     WHERE id=?`);
  type Agg = { head: number; headSeq: number; n: number; ti: number; to: number; cost: number; upd: number };
  const agg = new Map<string, Agg>();
  let inTx = false, batchN = 0, nSpawn = 0;
  const kinds = ["user", "assistant", "assistant", "tool_call", "tool_call", "tool_result", "tool_result"];
  const statuses = ["running", "completed", "failed"];
  const t0 = performance.now();

  for (const s of sessions) {
    const priorIds: number[] = []; const priorDepth: number[] = [];
    for (let seq = 1; seq <= s.count; seq++) {
      if (!inTx) { db.exec("BEGIN IMMEDIATE"); inTx = true; }
      const res = reserved.get(s.id)?.get(seq);
      let kind: string, status: string | null = null;
      if (res) { kind = res.kind; status = statuses[ri(3)]; }
      else if (rand() < 0.025) { kind = spawnKindOf(["worker", "peer:reviewer", "bash"][ri(3)]); status = statuses[ri(3)]; }
      else kind = kinds[ri(kinds.length)];
      if (status !== null) nSpawn++;

      let parentId: number | null = null, depth = 0;
      if (priorIds.length > 0) {
        let pi = priorIds.length - 1;
        if (priorIds.length > 1 && rand() < 0.03) {
          const lo = Math.max(0, priorIds.length - 64);
          pi = lo + ri(priorIds.length - lo);
        }
        parentId = priorIds[pi]; depth = priorDepth[pi] + 1;
      }
      const id = nextId++; const evTs = nextTs();
      const ti = ri(2000), to = ri(2000), cost = ri(50);
      const target = 4096 + Math.floor((rand() * 2 - 1) * 200);
      const core = `{"sid":"${s.id}","seq":${seq},"kind":"${kind}"${status ? `,"status":"${status}"` : ""},"pad":""}`;
      const payload = core.slice(0, -3) + "x".repeat(Math.max(0, target - core.length)) + `"}`;
      insEv.run(id, s.id, seq, parentId, depth, evTs, kind, status, null, ti, to, cost, payload);
      if (res) res.child.spawnEvent = id;
      priorIds.push(id); priorDepth.push(depth);

      const a = agg.get(s.id) ?? { head: id, headSeq: seq, n: 0, ti: 0, to: 0, cost: 0, upd: evTs };
      a.head = id; a.headSeq = seq; a.n++; a.ti += ti; a.to += to; a.cost += cost; a.upd = evTs;
      agg.set(s.id, a);

      if (++batchN >= BATCH) {
        for (const [sid, v] of agg) updSess.run(v.head, v.headSeq, v.n, v.ti, v.to, v.cost, v.upd, sid);
        agg.clear(); db.exec("COMMIT"); inTx = false; batchN = 0;
      }
    }
  }
  if (inTx) {
    for (const [sid, v] of agg) updSess.run(v.head, v.headSeq, v.n, v.ti, v.to, v.cost, v.upd, sid);
    agg.clear(); db.exec("COMMIT");
  }
  db.exec("BEGIN IMMEDIATE");
  const updSpawn = prep("UPDATE sessions SET spawn_event=? WHERE id=?");
  for (const s of sessions) if (s.parent) updSpawn.run(s.spawnEvent, s.id);
  db.exec("COMMIT");
  const loadMs = performance.now() - t0;
  const total = (prep("SELECT COUNT(*) AS n FROM events").get() as any).n;
  console.log(`loaded ${total} events, ${sessions.length} sessions, ~${nSpawn} spawn/job events in ${loadMs.toFixed(1)} ms`);

  // ---- cursors (resolved once, outside timing) ------------------------------
  const longest = (prep("SELECT id FROM sessions ORDER BY n_events DESC, id ASC LIMIT 1").get() as any).id;
  const seqAt = (sid: string, off: number) =>
    Number((prep("SELECT seq FROM events WHERE session_id=? ORDER BY seq LIMIT 1 OFFSET ?").get(sid, off) as any).seq);
  const headOf = (sid: string) =>
    Number((prep("SELECT head FROM sessions WHERE id=?").get(sid) as any).head);
  const secondLongOrRoot1 = sessions[1].id;
  const global15000 = Number((prep("SELECT id FROM events ORDER BY id LIMIT 1 OFFSET 14999").get() as any).id);

  // ---- queries (verbatim in proposal.md sec.3) -------------------------------
  const QUERIES: { name: string; sql: string; params: any[] }[] = [
    { name: "Q1 session_list", params: [],
      sql: `SELECT id,title,n_events,updated_ns,tokens_in_total,tokens_out_total,parent_session,spawn_event,agent,name,model,effort,head FROM sessions ORDER BY updated_ns DESC, id DESC LIMIT 50` },
    { name: "Q2 event_page", params: [longest, seqAt(longest, 999)],
      sql: `SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE session_id=? AND seq>? ORDER BY seq ASC LIMIT 100` },
    { name: "Q3 since_resume", params: [secondLongOrRoot1, seqAt(secondLongOrRoot1, 9)],
      sql: `SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE session_id=? AND seq>? ORDER BY seq ASC LIMIT 500` },
    { name: "Q4 stream_since", params: [global15000],
      sql: `SELECT id,session_id,seq,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE id>? ORDER BY id ASC LIMIT 500` },
    { name: "Q5 path", params: [headOf(longest)],
      sql: `WITH RECURSIVE path(id,walk) AS (SELECT id,0 FROM events WHERE id=? UNION ALL SELECT e.parent_id,p.walk+1 FROM events e JOIN path p ON e.id=p.id WHERE e.parent_id IS NOT NULL) SELECT e.id,e.parent_id,e.session_id,e.seq,e.depth,e.ts_ns,e.kind,e.tokens_in,e.tokens_out,e.payload FROM events e JOIN path p ON p.id=e.id ORDER BY p.walk DESC` },
    { name: "Q6 job_tree", params: [sessions[0].id],
      sql: `WITH RECURSIVE descendants(id) AS (SELECT id FROM sessions WHERE parent_session=? UNION ALL SELECT s.id FROM sessions s JOIN descendants d ON s.parent_session=d.id) SELECT s.id AS job_session_id,se.kind,s.status,s.agent,s.spawn_event,s.created_ns,s.updated_ns,s.n_events FROM descendants d CROSS JOIN sessions s ON s.id=d.id JOIN events se ON se.id=s.spawn_event ORDER BY s.created_ns ASC, s.id ASC` },
  ];

  console.log(`query | median_ms | p95_ms | rows`);
  for (const q of QUERIES) {
    const stmt = prep(q.sql);
    let rows = stmt.all(...q.params) as any[];
    const times: number[] = [];
    for (let i = 0; i < 20; i++) {
      const a = performance.now();
      rows = stmt.all(...q.params) as any[];
      times.push(performance.now() - a);
    }
    times.sort((x, y) => x - y);
    const median = (times[9] + times[10]) / 2;
    const p95 = times[Math.ceil(0.95 * times.length) - 1];
    console.log(`${q.name} | ${median.toFixed(3)} | ${p95.toFixed(3)} | ${rows.length}`);
    const plan = prep(`EXPLAIN QUERY PLAN ${q.sql}`).all(...q.params) as any[];
    console.log(`  EXPLAIN ${q.name}:`);
    for (const r of plan) console.log(`    ${r.detail}`);
  }

  // ---- size ------------------------------------------------------------------
  // Read page geometry first, then finalize every prepared statement so no
  // live statement pins the WAL, checkpoint it away, and report the REAL
  // on-disk total: main + wal. page_count*page_size is the logical DB size
  // (main already embodies it) and is reported separately, never added again.
  const pageSize = Number((prep("PRAGMA page_size").get() as any).page_size);
  const pageCount = Number((prep("PRAGMA page_count").get() as any).page_count);
  for (const s of liveStmts) { try { s.finalize(); } catch {} }
  liveStmts.length = 0;
  try { db.exec("PRAGMA wal_checkpoint(TRUNCATE)"); } catch {}
  const fsize = (p: string) => (existsSync(p) ? statSync(p).size : 0);
  const main = fsize(dbPath), wal = fsize(dbPath + "-wal"), shm = fsize(dbPath + "-shm");
  console.log(`db_size_bytes: ${main + wal} (page_count*page_size=${pageCount * pageSize}, main=${main}, wal=${wal}, shm=${shm})`);
  console.log(`RESULT ${TEAM}: ok`);
} finally {
  if (db) { try { db.close(); } catch {} }
  rmSync(dir, { recursive: true, force: true });
}