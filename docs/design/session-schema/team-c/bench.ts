// team-c canonical bench: bun + bun:sqlite only, seeded PRNG, tmp DB removed at exit.
import { Database } from "bun:sqlite";
import { mkdtempSync, readFileSync, rmSync, statSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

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
const rand = mulberry32(0x5eedc0de);
const BASE = 1_700_000_000_000_000_000;
const SPAWN_KINDS = ["agent_spawn", "peer_spawn", "bash_job"] as const;
const STATUSES = ["running", "done", "failed", "waiting"];

// ---------- dataset shape ----------
const N_ROOT = 60, N_CHILD = 40, N_SESS = 100, N_EVENTS = 20000;
const childKindIdx = (k: number) => (k < 24 ? 0 : k < 34 ? 1 : 2); // 24 worker, 10 peer, 6 bash
const childAgent = (k: number) => (k < 24 ? "worker" : k < 34 ? "peer:reviewer" : "bash");
const childParentRoot = (k: number) => k % 10; // roots 0..9 get 4 children each

const counts = new Array<number>(N_SESS).fill(0);
counts[0] = 3000; counts[1] = 2900; counts[2] = 3100;
{
  let rest = N_EVENTS - (3000 + 2900 + 3100); // 11000 over other 97
  const others = Array.from({ length: N_SESS }, (_, i) => i).filter((i) => i > 2);
  const base = Math.floor(rest / others.length);
  let rem = rest - base * others.length;
  for (const i of others) counts[i] = base + (rem-- > 0 ? 1 : 0);
}
const longest = counts.indexOf(Math.max(...counts)); // session idx 2 (3100)

type LocalEv = { parent: number | null; kind: string; tin: number; tout: number; target: number; status: string | null; spawnChild: number };
const rootsChildren: number[][] = Array.from({ length: N_ROOT }, () => []);
for (let k = 0; k < N_CHILD; k++) rootsChildren[childParentRoot(k)].push(k);

const locals: LocalEv[][] = [];
const spawnLocalOfChild: number[] = new Array(N_CHILD).fill(-1);
for (let s = 0; s < N_SESS; s++) {
  const arr: LocalEv[] = [];
  const isRoot = s < N_ROOT;
  const designated = new Map<number, number>(); // local idx -> child k
  if (isRoot) rootsChildren[s].forEach((k, j) => designated.set(7 + j * 10, k));
  let chainHead = -1;
  for (let i = 0; i < counts[s]; i++) {
    const target = Math.round(4096 * (0.95 + rand() * 0.10));
    const tin = Math.floor(rand() * 2000), tout = Math.floor(rand() * 800);
    let kind: string, parent: number | null, status: string | null = null, spawnChild = -1;
    if (designated.has(i)) {
      const k = designated.get(i)!;
      kind = SPAWN_KINDS[childKindIdx(k)];
      parent = chainHead >= 0 ? chainHead : null;
      chainHead = i; spawnChild = k; status = STATUSES[Math.floor(rand() * STATUSES.length)];
      spawnLocalOfChild[k] = i;
    } else if (rand() < 0.03 && chainHead >= 5 && i < counts[s] - 1) {
      parent = Math.floor(rand() * (chainHead + 1)); // branch off an earlier event; chain head unchanged
      kind = pickKind();
      if (SPAWN_KINDS.includes(kind as any)) status = STATUSES[Math.floor(rand() * STATUSES.length)];
    } else {
      kind = pickKind();
      parent = chainHead >= 0 ? chainHead : null;
      chainHead = i;
      if (SPAWN_KINDS.includes(kind as any)) status = STATUSES[Math.floor(rand() * STATUSES.length)];
    }
    arr.push({ parent, kind, tin, tout, target, status, spawnChild });
  }
  locals.push(arr);
}
function pickKind(): string {
  const r = rand();
  if (r < 0.18) return "user";
  if (r < 0.50) return "assistant";
  if (r < 0.72) return "tool_call";
  if (r < 0.94) return "tool_result";
  return SPAWN_KINDS[Math.floor(rand() * 3)];
}

// ---------- merge sessions into one insertion order (children gated on their spawn event) ----------
const gidOf: number[][] = locals.map((a) => new Array<number>(a.length).fill(0));
const order: { s: number; l: number }[] = [];
{
  const ptr = new Array<number>(N_SESS).fill(0);
  const spawnEmitted = new Array<boolean>(N_CHILD).fill(false);
  const childOfSession = new Map<number, number>();
  for (let k = 0; k < N_CHILD; k++) childOfSession.set(N_ROOT + k, k);
  let gid = 0;
  while (order.length < N_EVENTS) {
    const eligible: number[] = [];
    let totalRem = 0;
    for (let s = 0; s < N_SESS; s++) {
      if (ptr[s] >= counts[s]) continue;
      const k = childOfSession.get(s);
      if (k !== undefined && !spawnEmitted[k]) continue;
      eligible.push(s); totalRem += counts[s] - ptr[s];
    }
    let x = rand() * totalRem, s = eligible[0];
    for (const c of eligible) { x -= counts[c] - ptr[c]; if (x < 0) { s = c; break; } }
    const l = ptr[s]++;
    gidOf[s][l] = ++gid;
    order.push({ s, l });
    const ev = locals[s][l];
    if (ev.spawnChild >= 0) spawnEmitted[ev.spawnChild] = true;
  }
}
const spawnGidOfChild = (k: number) => gidOf[childParentRoot(k)][spawnLocalOfChild[k]];
const tsOfGid = (gid: number) => BASE + gid * 1_000_003;

function payloadFor(gid: number, s: number, l: number, ev: LocalEv): string {
  const skeleton = JSON.stringify({ g: gid, s: s + 1, l, kind: ev.kind, ...(ev.status ? { status: ev.status } : {}), pad: "" });
  const padLen = Math.max(0, ev.target - skeleton.length);
  return skeleton.replace('"pad":""', `"pad":"${"x".repeat(padLen)}"`);
}

// ---------- build DB in tmpdir ----------
const dir = mkdtempSync(join(tmpdir(), "oir-t03c-"));
const dbPath = join(dir, "bench.db");
const db = new Database(dbPath);
const tLoad0 = performance.now();
try {
  db.exec(readFileSync(join(import.meta.dir, "schema.sql"), "utf8"));
  const insSess = db.prepare(
    `INSERT INTO sessions(id,created_ns,updated_ns,head,cwd,title,parent_session,spawn_event,agent,name,model,effort)
     VALUES (?,?,?,?,?,?,?,?,?,?,?,?)`);
  const MODELS = ["claude-sonnet", "gpt-5", "claude-opus", ""], EFFORTS = ["low", "medium", "high"];
  db.exec("BEGIN IMMEDIATE");
  for (let s = 0; s < N_SESS; s++) {
    const isRoot = s < N_ROOT;
    const k = s - N_ROOT;
    insSess.run(
      s + 1,
      tsOfGid(gidOf[s][0]) - 5000, tsOfGid(gidOf[s][0]) - 5000, null,
      `/work/proj-${s % 7}`, `Session ${s}`,
      isRoot ? null : childParentRoot(k) + 1,
      isRoot ? null : spawnGidOfChild(k),
      isRoot ? null : childAgent(k),
      isRoot ? "" : `job-${k}`,
      MODELS[s % 4], EFFORTS[s % 3],
    );
  }
  db.exec("COMMIT");

  const insEv = db.prepare(
    `INSERT INTO events(id,session_id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload) VALUES (?,?,?,?,?,?,?,?)`);
  const updSess = db.prepare(
    `UPDATE sessions SET n_events=n_events+?, tok_in=tok_in+?, tok_out=tok_out+?, updated_ns=?, head=? WHERE id=?`);
  const BATCH = 1000;
  for (let i = 0; i < order.length; i += BATCH) {
    const delta = new Map<number, { n: number; tin: number; tout: number; ts: number; head: number }>();
    db.exec("BEGIN IMMEDIATE");
    for (const { s, l } of order.slice(i, i + BATCH)) {
      const ev = locals[s][l], gid = gidOf[s][l];
      insEv.run(gid, s + 1, ev.parent !== null ? gidOf[s][ev.parent] : null, tsOfGid(gid), ev.kind, ev.tin, ev.tout, payloadFor(gid, s, l, ev));
      const d = delta.get(s) ?? { n: 0, tin: 0, tout: 0, ts: 0, head: 0 };
      d.n++; d.tin += ev.tin; d.tout += ev.tout; d.ts = tsOfGid(gid); d.head = gid;
      delta.set(s, d);
    }
    for (const [s, d] of delta) updSess.run(d.n, d.tin, d.tout, d.ts, d.head, s + 1);
    db.exec("COMMIT");
  }
  const loadMs = performance.now() - tLoad0;

  // ---------- cursors (derived once, untimed; = opaque Last-Event-ID values) ----------
  const longestId = longest + 1;
  const cursorQ2 = gidOf[longest][999];       // after 1000th event of longest
  const q3Session = 1;                        // session idx 1 (id 2)
  const cursorQ3 = gidOf[q3Session][9];       // after its 10th event
  const cursorQ4 = 15000;                     // gid == insertion position, so id of 15000th event
  const leafQ5 = gidOf[longest][counts[longest] - 1];
  const rootQ6 = 1;                           // root idx 0, has 4 children

  const QUERIES: { name: string; sql: string; params: any[] }[] = [
    { name: "Q1 session_list", params: [],
      sql: `SELECT id,title,n_events,updated_ns,tok_in AS tokens_in_total,tok_out AS tokens_out_total,parent_session,spawn_event,agent,name,model,effort,head FROM sessions ORDER BY updated_ns DESC,id DESC LIMIT 50` },
    { name: "Q2 event_page", params: [longestId, cursorQ2],
      sql: `SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE session_id=? AND id>? ORDER BY id LIMIT 100` },
    { name: "Q3 since_resume", params: [q3Session + 1, cursorQ3],
      sql: `SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE session_id=? AND id>? ORDER BY id LIMIT 500` },
    { name: "Q4 stream_since", params: [cursorQ4],
      sql: `SELECT id,session_id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload FROM events WHERE id>? ORDER BY id LIMIT 500` },
    { name: "Q5 path", params: [leafQ5, longestId],
      sql: `WITH RECURSIVE p(id,depth) AS (SELECT id,0 FROM events WHERE id=? AND session_id=? UNION ALL SELECT e.parent_id,p.depth+1 FROM events e JOIN p ON e.id=p.id WHERE e.parent_id IS NOT NULL) SELECT e.id,e.session_id,e.parent_id,e.ts_ns,e.kind,e.tokens_in,e.tokens_out,e.payload FROM events e JOIN p USING(id) ORDER BY p.depth DESC` },
    { name: "Q6 job_tree", params: [rootQ6],
      sql: `WITH RECURSIVE tree(id,depth) AS (SELECT id,0 FROM sessions WHERE id=? UNION ALL SELECT s.id,tree.depth+1 FROM sessions s JOIN tree ON s.parent_session=tree.id) SELECT s.id,e.kind AS kind,json_extract(e.payload,'$.status') AS status,s.agent,s.spawn_event,s.created_ns,s.updated_ns,s.n_events FROM tree JOIN sessions s ON s.id=tree.id LEFT JOIN events e ON e.id=s.spawn_event WHERE tree.depth>0 ORDER BY tree.depth,s.created_ns,s.id` },
  ];

  console.log(`load_ms=${loadMs.toFixed(1)} events=${N_EVENTS} sessions=${N_SESS} longest_session=${longestId} leaf=${leafQ5}`);
  console.log("query | median_ms | p95_ms | rows");
  const liveStmts: any[] = [];
  for (const q of QUERIES) {
    const stmt = db.prepare(q.sql); liveStmts.push(stmt);
    const rows0 = stmt.all(...q.params) as any[];
    const times: number[] = [];
    let nrows = rows0.length;
    for (let r = 0; r < 21; r++) { // 1 warmup + 20 timed
      const t = performance.now();
      const rows = stmt.all(...q.params) as any[];
      const dt = performance.now() - t;
      if (r > 0) times.push(dt);
      nrows = rows.length;
    }
    times.sort((a, b) => a - b);
    const median = (times[9] + times[10]) / 2;
    const p95 = times[Math.ceil(0.95 * times.length) - 1];
    console.log(`${q.name} | ${median.toFixed(3)} | ${p95.toFixed(3)} | ${nrows}`);
    const planStmt = db.prepare(`EXPLAIN QUERY PLAN ${q.sql}`); liveStmts.push(planStmt);
    const plan = planStmt.all(...q.params) as any[];
    console.log(`  EXPLAIN ${q.name}: ${plan.map((p) => p.detail).join(" ; ")}`);
  }

  for (const st of liveStmts) { try { st.finalize(); } catch {} }
  try { db.exec("PRAGMA wal_checkpoint(TRUNCATE)"); } catch {}
  const pc = (db.query("PRAGMA page_count").get() as any).page_count as number;
  const ps = (db.query("PRAGMA page_size").get() as any).page_size as number;
  const pageBytes = pc * ps;
  let fileBytes = 0; const parts: string[] = [];
  for (const suffix of ["", "-wal", "-shm"]) {
    const p = dbPath + suffix;
    if (existsSync(p)) { const sz = statSync(p).size; fileBytes += sz; parts.push(`${suffix || "main"}=${sz}`); }
  }
  console.log(`db_size_bytes=${pageBytes} (page_count*page_size pages=${pc} page_size=${ps}; files: ${parts.join(" ")}; logical+wal=${pageBytes + (existsSync(dbPath + "-wal") ? statSync(dbPath + "-wal").size : 0)})`);
} finally {
  try { db.close(); } catch {}
  rmSync(dir, { recursive: true, force: true });
}
console.log("RESULT team-c: ok");