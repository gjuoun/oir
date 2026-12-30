# OIR-186 team-b — Event log + same-transaction projections

**Stance.** One append-only event log is the sole source of truth. Everything
the future UI (OIR-172) reads at list/overview scale — per-session counters,
heads, totals, the job tree — is a *projection* maintained in the same
`BEGIN IMMEDIATE` flush transaction that writes the events, so a committed
batch is never half-visible and every projection is rebuildable from the log.
No new dependencies (SQLite via bundled rusqlite only), single writer
(one connection, one `Mutex<State>`, one flusher thread) unchanged.

Two deliberate deviations from the Jun synthesis
(`2026-12-30/seq-elegance/synthesis.md`), with evidence in §5:

1. **Global integer event id, no per-session seq column** (synthesis
   "B + `seq > N`" and agent-5 "delete seq"): the id *is* the global insertion
   order, the per-session order (a subsequence), and the SSE cursor.
2. **Id no-reuse is bought by block leasing, not by a DB counter write per
   append** (synthesis B, agent-1): one durable reservation per 1024 ids.
   Pending ids handed out before a crash are never reused (holes, allowed),
   at ~1/1024 of the per-append transaction cost.

## 1. Schema

`schema.sql` is the complete DDL (executed verbatim by `bench.ts`). Tables:

| table | role | key columns / notes |
|---|---|---|
| `meta` | durable allocator + schema version | `key/value`; row `id_high_water` = highest event id ever *reserved* |
| `sessions` | base registry (identity, written synchronously by `create_session`) | `id TEXT PK`, `created_ns`, `cwd`, `title`, `parent_session`, `root_session` (self for roots, copied at creation), `spawn_event` (soft pointer, see below), `agent`, `name`, `model`, `effort` |
| `session_stats` | **projection**: per-session summary | PK `session_id`; `n_events`, `tokens_in_total`, `tokens_out_total`, `cost_micros_total`, `updated_ns`, `last_id`, `head_id`, `head_depth` |
| `events` | **the log** (source of truth, append-only) | `id INTEGER PK`, `session_id`, `parent_id`, `depth`, `ts_ns`, `kind`, `job_status`, `job_ref`, `tokens_in/out`, `cost_micros`, `tainted`, `payload BLOB` |
| `jobs` | **projection**: one row per spawn/job event | PK `spawn_event_id`; `root_session`, `parent_session`, `session_id` (nullable), `kind`, `agent`, `name`, `status`, `created_ns`, `updated_ns`, `ended_ns`, `n_events` |
| `mcp_catalog`, `blobs`, `projects` | unchanged from current migrated schema | write paths out of scope |

Rationale, column by column where it is not obvious:

- **`events.id INTEGER PRIMARY KEY`** is the rowid alias. It replaces the
  current `e_{ts:016x}{rand:08x}` text id: 8-byte integer vs ~26-byte text in
  every index and pointer, insertion-ordered B-tree locality (a new event
  lands at the right edge; its parent is usually on a nearby page), and a
  natural global cursor. No clock is involved in identity or order.
  `CHECK (id > 0)`, `CHECK (parent_id IS NULL OR parent_id < id)` encode the
  invariant that a parent is allocated before its child — paths are acyclic
  by construction and recursion always terminates.
- **`depth`** (parent depth + 1, computed at append) makes path output
  (`ORDER BY depth`) free of a depth counter in the CTE and gives the UI tree
  indentation O(1). Cost: one smallint per row.
- **`job_status` / `job_ref`** are the typed form of spawn/status updates.
  The kernel passes them in `AppendOptions` at append time; payload remains
  opaque JSON and is never parsed by the store (no `json1` dependency, no
  per-row SQL/JSON in the flush). `job_ref` = the spawn event whose job this
  event updates. Because status thus lives on log rows, `jobs` is fully
  rebuildable (§2.5).
- **`cost_micros`** on events + `cost_micros_total` in stats: cost is a
  property of the event as append-time opts (priced by the caller, who knows
  the model); the log stays the source for the swarm overview sum.
- **`sessions.root_session`** is denormalised at creation (parent lookup,
  once per session, not per event): job-tree and descendant queries become
  single index ranges instead of recursive walks of the session tree.
- **`sessions.spawn_event` has no FK** (plain `INTEGER`): a child session is
  created while its spawn event is still pending in memory, so an FK would
  reject the legitimate order. It is safe by construction (the flusher
  inserts the spawn event in the same batch era; FKs that *can* be honoured
  under pending semantics — `events.session_id`, `events.parent_id`,
  `events.job_ref`, `session_stats.session_id`, `jobs.*` — are declared).
- **`ts_ns` is display data only.** It is stored from the caller's clock at
  append, kept in `updated_ns` as `MAX` for "last activity" sorting, and
  never used for identity or ordering anywhere (Q1 sorts by the projection
  column `updated_ns`, which is a summary, not event order).
- **`payload BLOB`** (JSON bytes) stays inline in the log row: every UI
  event query (Q2–Q5) returns payload, so splitting it out would add a join
  to the hot path for no read win (§5).

Indexes (each exists for a named query in §3; nothing speculative):

| index | serves |
|---|---|
| `idx_events_session (session_id, id)` | Q2/Q3 per-session range + cursor, counts |
| `idx_events_parent (parent_id, id)` | children-of-node in the event tree (path itself uses the PK) |
| `idx_events_job_ref (job_ref, id) WHERE job_ref IS NOT NULL` | jobs rebuild / status replay |
| `idx_stats_updated (updated_ns DESC, session_id DESC)` | Q1 order, swarm aggregates |
| `idx_sessions_parent (parent_session, created_ns, id)` | session children, root listing |
| `idx_sessions_root (root_session, created_ns, id)` | all descendants of a root |
| `idx_sessions_cwd (cwd, created_ns DESC, id DESC)` | latest-session-for-cwd (existing behaviour) |
| `idx_jobs_root (root_session, created_ns, spawn_event_id)` | Q6 job tree, in display order |
| `idx_jobs_session UNIQUE (session_id) WHERE session_id IS NOT NULL` | flush-time session→job bump; one spawn per child session |
| `idx_jobs_running (updated_ns) WHERE ended_ns IS NULL` | swarm "running now" |

Pragmas (all in `schema.sql`, rationale):

- `page_size = 16384` — set before any table on a fresh DB. Payloads are
  ~4 KiB (real store average ≈3.8 KiB, agent-1): at 4 KiB pages rows
  overflow; at 8 KiB only one ~4.2 KiB row fits per page (2 × 4.2 KiB >
  usable page), wasting half of every page — measured 8,203 B/row.
  At 16 KiB ~3 rows pack per page with no overflow — 5,464 B/row — and
  Q2/Q5 reads fetch neighbours together.
- `journal_mode = WAL` — the single writer never blocks HTTP/SSE readers
  at the SQLite level (the in-process `Mutex` still serialises access to
  the one connection; see §4).
- `synchronous = FULL` — flushes are already batched (cap 64 / 2–50 ms), so
  an fsync per flush is amortised over the batch, unlike per-append
  counters (agent-1 measured 69 µs/append at FULL vs 12 µs at NORMAL).
  FULL is also what makes block-leased ids durable before being handed out
  (§2.3); NORMAL could roll back a lease tx on power loss and reuse ids.
- `cache_size = -16384` (16 MiB; was `-8` = 8 KiB) — path and SSE scans
  re-read many 4 KiB payload pages; 8 KiB of cache served no purpose once
  the daemon holds exactly one store connection.
- `foreign_keys = ON`, `busy_timeout = 5000`, `temp_store = MEMORY`,
  `journal_size_limit = 16 MiB` — as today.
- No backward compatibility: `user_version = 1`, fresh tables, no migration
  path (per brief). The old text ids, correlated `COUNT(*)`/`MAX(ts_ns)`
  session subqueries in `rows.rs:SESSION_COLS`, and `sessions.head` are gone;
  head lives in `session_stats`.
## 2. Write path

State (all behind the existing single `Mutex<State>`, one connection):

```text
State {
  conn, pending: Vec<Event>,               // append order; flushed at cap/deadline
  pending_by_id: HashMap<i64, usize>,       // id -> index in pending (path overlay)
  pending_agg: HashMap<sid, Agg>,           // per-session {cnt,tin,tout,cost,max_ts,last_id,last_depth}
                                            // maintained at append: O(1) read-your-writes overlay
  heads: HashMap<sid, Option<(head_id, head_depth)>>,  // append parent resolution
  next_id: i64, block_end: i64,             // leased id block (next_id..=block_end)
  sticky: Option<String>, stop: bool, deadline: Option<Instant>,
}
```

Flush trigger policy is unchanged from today (`batch.rs`): depth ≥ 64 →
immediate, else dynamic deadline `clamp(50 − (depth−1)·4, 2, 50) ms`;
flusher thread wakes on the condvar (`writer.rs`). Pending is therefore
bounded (~64) in the healthy path, which bounds every overlay scan.

### 2.1 `append(sid, kind, payload, opts) -> Event`

Under the mutex, no SQL in the common case:

1. Resolve `(canonical sid, head)` from `heads` (DB fallback
   `SELECT head_id, head_depth FROM session_stats WHERE session_id=?` on
   cache miss — same pattern as today's `resolve_head`).
2. Parent/depth: default parent = head, depth = head_depth+1 (0 if none).
   Explicit `opts.parent_id` (branch/fork): look the parent up in
   `pending_by_id`, else `SELECT depth FROM events WHERE id=?` (PK lookup).
3. **Id**: `id = next_id++`. If `next_id > block_end`, lease a new block
   first (§2.3) — this is the only SQL an append can ever run, once per
   1024 appends.
4. Build the `Event { id, parent_id, depth, ts_ns: now_ns(), kind,
   job_status: opts.job_status, job_ref: opts.job_ref, tokens, cost,
   tainted, payload }`, push to `pending`, index it in `pending_by_id`,
   fold it into `pending_agg[sid]`, set `heads[sid] = (id, depth)`.
5. `note_append()` flush policy (above); notify flusher if due.

Read-your-writes: every read merges `pending`/`pending_agg`/`heads` under
the same mutex (today's `overlay_session`, generalised). Because ids are
allocated at append, pending events already have stable ids, parents and
depth — an SSE client can be handed a pending event's id and resume with
`id > cursor` after the flush with no gap and no duplicate (§2.3 is what
makes this crash-safe).

### 2.2 `flush_locked()` — one transaction

```sql
BEGIN IMMEDIATE;
-- 1. events, in pending order, explicit ids (parents precede children,
--    so FK + CHECK(parent_id < id) hold inside the batch):
INSERT INTO events(id,session_id,parent_id,depth,ts_ns,kind,job_status,job_ref,
                   tokens_in,tokens_out,cost_micros,tainted,payload)
VALUES (?,?,?,?,?,?,?,?,?,?,?,?);            -- per pending event
-- 2. projection: one grouped UPDATE per touched session (from pending_agg):
UPDATE session_stats
   SET n_events = n_events + ?cnt,
       tokens_in_total = tokens_in_total + ?tin,
       tokens_out_total = tokens_out_total + ?tout,
       cost_micros_total = cost_micros_total + ?cost,
       updated_ns = MAX(updated_ns, ?max_ts),
       last_id = ?last_id, head_id = ?last_id, head_depth = ?last_depth
 WHERE session_id = ?sid;
--    (head := last appended in the batch. set_head cannot interleave: it
--     flushes first, under the same mutex.)
-- 3. bump pre-existing jobs of touched child sessions:
UPDATE jobs SET n_events = n_events + ?cnt, updated_ns = MAX(updated_ns, ?max_ts)
 WHERE session_id = ?sid;                     -- sessions getting a new job in
                                              -- step 4 are excluded (not inserted yet)
-- 4. new jobs from this batch's spawn events, and status updates:
INSERT INTO jobs(spawn_event_id,root_session,parent_session,session_id,kind,agent,
                 name,status,created_ns,updated_ns,ended_ns,n_events)
VALUES (?event_id, ?root, ?session, ?child_or_NULL, ?kind, ?agent, ?name,
        ?status, ?ts, ?ts, ?ended_or_NULL,
        COALESCE((SELECT n_events FROM session_stats WHERE session_id = ?child), 1));
UPDATE jobs SET status = ?st, updated_ns = ?ts,
                ended_ns = CASE WHEN ?terminal THEN ?ts ELSE ended_ns END
 WHERE spawn_event_id = ?job_ref;             -- events with job_ref, in id order
COMMIT;
```

`root` for step 4 is read once per spawning session
(`SELECT root_session FROM sessions WHERE id=?`, cached alongside `heads`);
`child`/`agent`/`name` come from `opts` of the spawn append (the kernel
knows which child session it is about to create; for sessionless bash jobs
`child = NULL`, `n_events` starts at 1 and is not session-bumped).
Ordering 2→3→4 inside the tx means a child whose events were flushed in
earlier batches (before its spawn event flushes) still gets the correct
starting `n_events` from the subquery at job-insert time.

On success: clear `pending`, `pending_by_id`, `pending_agg`, deadline.
On any error: `ROLLBACK`, keep the whole pending queue, set `sticky`
(next write/flush returns the error) — exactly today's failure semantics,
now covering projections atomically with the log.

### 2.3 Id allocation: block leasing (the seq answer)

SQLite has no per-group sequence; Jun's research (synthesis) split on
whether pending must have a number. Here pending *must* have an id
(parent/head/SSE), so the number must be allocated at append. Options were:
per-append DB counter (`UPDATE … RETURNING`, synthesis B: never reuses,
but one autocommit + WAL page per append — agent-1: 69 µs FULL / 12 µs
NORMAL), or an in-memory counter seeded from `MAX(id)` at open (agent-5:
fast, but reuses ids of pending events a crash tore away — an SSE client
resuming with `seq > N` then silently misses the event that reused N).

Team-b leases blocks, getting B's guarantee at agent-5's cost:

- Invariant: **`meta.id_high_water` ≥ every id ever handed out.** A block
  is reserved *before* any id in it is exposed:
  `BEGIN IMMEDIATE; UPDATE meta SET value = value + 1024 WHERE key='id_high_water' RETURNING value; COMMIT;`
  (FULL ⇒ durable before the first id is used).
  Refill happens at the rare append that exhausts the block (under the
  mutex; the flusher is the same lock, so no race).
- `Store::open`: read `id_high_water`, take
  `base = max(high_water, COALESCE((SELECT MAX(id) FROM events),0))`
  (the MAX is belt-and-braces against manual DB surgery), reserve the
  first block the same way, seed `next_id = base+1, block_end = base+1024`.
- Crash: leased-but-unused ids become holes — explicitly allowed by the
  brief and by every consumer here (`id > cursor`, never density).
  Handed-out-but-unflushed ids are never reused, so a pre-crash SSE
  `Last-Event-ID` can only skip a hole, never miss a different event.
- Flush does **not** touch `meta`: the lease already persisted the
  high-water ahead of the batch. One counter row, one write per 1024 events.

There is no per-session seq anywhere: per-session order is `id` order
filtered by `session_id` (`idx_events_session`), "the Nth event of a
session" is `ORDER BY id LIMIT 1 OFFSET N-1` (a covering-index probe, used
only to seed cursors), and denseness is promised nowhere (see §4).

### 2.4 `create_session` / `set_head` / `set_title` (unchanged shape)

- `create_session`: synchronous, one tx:
  `INSERT INTO sessions(...)` (+ `root_session` = parent's root or self,
  `spawn_event` from opts) and `INSERT INTO session_stats(session_id,
  updated_ns) VALUES (?, created_ns)`; seed `heads[sid]` from `opts.head`
  if given (fork: depth via PK lookup of that event).
- `set_head`: flush first (existing rule), then
  `UPDATE session_stats SET head_id=?id, head_depth=?d WHERE session_id=?`
  + cache update. Head is a projection column, so the Q5-by-head query
  reads it from stats with no join ambiguity.
- `set_title` / `set_run_config`: as today, on `sessions`.

### 2.5 Crash recovery & projection rebuild

- Process crash: SQLite WAL recovery replays committed flushes; the torn
  tail rolls back. Unflushed pending is lost (documented semantics today:
  SIGKILL loses only unflushed pending; a `-p` run flushes before return).
  Leased ids are holes (§2.3). Nothing else to repair: log + projections
  commit or roll back *together*, so stats/jobs can never describe events
  that don't exist or miss events that do (within committed history).
- Rebuild (e.g. after manual surgery, or to validate): stats from the log —

```sql
BEGIN IMMEDIATE;
UPDATE session_stats SET
  n_events = (SELECT COUNT(*) FROM events e WHERE e.session_id = session_stats.session_id),
  tokens_in_total = (SELECT COALESCE(SUM(tokens_in),0) FROM events e WHERE e.session_id = session_stats.session_id),
  tokens_out_total = (SELECT COALESCE(SUM(tokens_out),0) FROM events e WHERE e.session_id = session_stats.session_id),
  cost_micros_total = (SELECT COALESCE(SUM(cost_micros),0) FROM events e WHERE e.session_id = session_stats.session_id),
  updated_ns = (SELECT COALESCE(MAX(ts_ns), updated_ns) FROM events e WHERE e.session_id = session_stats.session_id),
  last_id = (SELECT MAX(id) FROM events e WHERE e.session_id = session_stats.session_id),
  head_id = (SELECT MAX(id) FROM events e WHERE e.session_id = session_stats.session_id);
DELETE FROM jobs;
INSERT INTO jobs(spawn_event_id,root_session,parent_session,session_id,kind,agent,name,
                 status,created_ns,updated_ns,ended_ns,n_events)
SELECT e.id, s.root_session, e.session_id, child.id, e.kind,
       COALESCE(child.agent,'bash'), COALESCE(child.name,''), COALESCE(e.job_status,'running'),
       e.ts_ns, e.ts_ns, CASE WHEN e.job_status IS NULL OR e.job_status='running' THEN NULL ELSE e.ts_ns END,
       CASE WHEN child.id IS NULL THEN 1
            ELSE COALESCE((SELECT n_events FROM session_stats WHERE session_id=child.id),0) END
FROM events e
JOIN sessions s ON s.id = e.session_id
LEFT JOIN sessions child ON child.spawn_event = e.id
WHERE e.kind IN ('agent_spawn','peer_spawn','bash_job');
-- replay later status updates in log order:
UPDATE jobs SET status = (SELECT job_status FROM events WHERE job_ref = jobs.spawn_event_id
                           ORDER BY id DESC LIMIT 1),
  updated_ns = (SELECT ts_ns FROM events WHERE job_ref = jobs.spawn_event_id ORDER BY id DESC LIMIT 1),
  ended_ns = CASE WHEN (SELECT job_status FROM events WHERE job_ref = jobs.spawn_event_id
                         ORDER BY id DESC LIMIT 1) = 'running' THEN NULL
                  ELSE (SELECT ts_ns FROM events WHERE job_ref = jobs.spawn_event_id ORDER BY id DESC LIMIT 1) END
WHERE EXISTS (SELECT 1 FROM events WHERE job_ref = jobs.spawn_event_id);
COMMIT;
```

One honest exception: a `set_head` that moved a head *backwards* is a
runtime pointer move, not a log event, so a rebuild resets `head_id` to
`last_id`. Counters/totals/jobs — everything the UI aggregates — rebuild
exactly.
## 3. Read path (UI / OIR-172)

All queries below are verbatim in `bench.ts` (Q1–Q6) and were explained
there. Every read runs under the state mutex (one connection) with the
pending overlay of §2.1 applied in Rust: `pending_agg` folds into
`session_stats` rows, `pending` is scanned for `id > cursor` tails
(bounded by the flush cap), and `path` walks `pending_by_id` before
issuing the DB recursion. The SQL shown is the persisted side.

**Session list — Q1** (top 50 by last activity; aggregates over *all*
sessions, roots and children — filtering to roots is the caller's
`WHERE s.parent_session IS NULL` variant):

```sql
SELECT s.id, s.title, st.n_events, st.updated_ns, st.tokens_in_total, st.tokens_out_total,
       s.parent_session, s.spawn_event, s.agent, s.name, s.model, s.effort, st.head_id AS head
FROM session_stats st JOIN sessions s ON s.id = st.session_id
ORDER BY st.updated_ns DESC, st.session_id DESC LIMIT 50;
```

**Session summary** (one session): same join with `WHERE s.id = ?1`
(PK + PK; counters O(1) from the projection instead of today's correlated
`COUNT(*)`/`MAX(ts_ns)` over that session's events).

**Event history page — Q2** (timeline cursor pagination; in production the
cursor is simply the last id of the previous page —
`WHERE session_id=?1 AND id > ?cursor ORDER BY id LIMIT 100` — the
OFFSET form below is the "open at event N" seeding the bench specifies):

```sql
SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
WHERE session_id = ?1 AND id > (SELECT id FROM events WHERE session_id = ?1
                                ORDER BY id LIMIT 1 OFFSET 999)
ORDER BY id LIMIT 100;
```

**Per-session SSE / since incremental — Q3** (`Last-Event-ID` = global
event id; resume is `id > cursor`, holes skipped naturally). Production
form is the same query with the client-supplied cursor in place of the
OFFSET probe:

```sql
SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
WHERE session_id = ?1 AND id > (SELECT id FROM events WHERE session_id = ?1
                                ORDER BY id LIMIT 1 OFFSET 9)
ORDER BY id LIMIT 500;
```

**Global stream resume — Q4** (one SSE for the whole swarm). The timed
query is the production form, `id > ?cursor` on the PK; the bench resolves
"the 15000th event" to that cursor once, outside the timed runs, exactly
as a reconnecting client's `Last-Event-ID` would supply it (resolving it
per-run via OFFSET would walk 15000 payload-bearing leaf pages — measured
21 ms vs 0.4 ms for the cursor form, which is why no production path does
that):

```sql
SELECT id, session_id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload FROM events
WHERE id > ?1 ORDER BY id LIMIT 500;
```

SSE serving loop (no long-held lock): poll — take the mutex briefly, run
the DB query for `id > cursor` (and snapshot any `pending` with
`id > cursor`, newest last), release, write frames with `id: <event id>`,
sleep ~25 ms or wait on a flush condvar kick. Pending events are emitted
with their already-allocated ids; the next poll dedupes by
`id > last_emitted` across the pending→persisted transition.

**Path by head — Q5** (root→leaf for the session's head; persisted side.
Pending tail: walk `pending_by_id` from the leaf to its persisted anchor,
then this CTE; concatenate):

```sql
WITH RECURSIVE path(id) AS (
  SELECT id FROM events WHERE id = ?1
  UNION ALL
  SELECT e.parent_id FROM events e JOIN path p ON e.id = p.id WHERE e.parent_id IS NOT NULL
)
SELECT e.id, e.parent_id, e.session_id, e.ts_ns, e.kind, e.tokens_in, e.tokens_out, e.payload
FROM events e JOIN path p ON e.id = p.id ORDER BY e.depth ASC;
```

**Job tree — Q6** (all descendant jobs of one root; `root_session` was
denormalised at spawn, so no recursion and no session-tree walk):

```sql
SELECT COALESCE(session_id, 'job:' || spawn_event_id) AS id, kind, status, agent,
       spawn_event_id AS spawn_event, created_ns, updated_ns, n_events
FROM jobs WHERE root_session = ?1 ORDER BY created_ns, spawn_event_id;
```

**Swarm overview** (tokens/cost/running totals, O(#sessions + #jobs)):

```sql
SELECT (SELECT COUNT(*) FROM session_stats) AS sessions,
       COALESCE(SUM(tokens_in_total),0) AS tokens_in,
       COALESCE(SUM(tokens_out_total),0) AS tokens_out,
       COALESCE(SUM(cost_micros_total),0) AS cost_micros,
       (SELECT MAX(updated_ns) FROM session_stats) AS last_activity
FROM session_stats;
SELECT COUNT(*) AS running_jobs FROM jobs WHERE ended_ns IS NULL;
```

**Descendant sessions** (when the tree panel expands sessions, not jobs):
`SELECT ... FROM sessions WHERE root_session = ?1 ORDER BY created_ns, id`
(`idx_sessions_root`); children of one node: `idx_sessions_parent`.

## 4. Trade-offs

- **Write amplification, deliberately at flush granularity.** Per batch:
  one `INSERT` per event + one stats `UPDATE` per *touched session* (not
  per event) + one jobs update per touched child session + one insert per
  spawn. At the depth-64 cap that is ≪1 extra write per event, all inside
  the transaction the flusher already pays for. The rejected alternative
  (triggers) pays per row and hides the logic in the schema (§5).
- **Duplication.** Counters/totals/head/status exist twice (log + jobs/
  stats). Storage is trivial next to 4 KiB payloads (~80 MB at bench
  scale); the cost is the rebuild discipline (§2.5), with the single
  documented exception that a backwards `set_head` is not rebuildable.
- **No dense per-session seq.** Consumers must not assume `+1` steps:
  a session's ids jump by other sessions' events and by lease holes.
  "Nth event" costs one OFFSET probe when genuinely needed (deep-link),
  and is never on a paging hot path (cursors carry the last id).
- **Integer ids are less self-describing** than `e_<ts><rand>`: no
  embedded time (a feature — order no longer pretends to be clock order),
  and debugging by eyeballing a session needs a join. Session ids stay
  short text (`s_xxxxxx`) because those are user-facing handles.
- **Lease waste**: up to 1023 ids per crash/open are burned as holes.
  At 1024/block this is invisible; the block size trades refill-tx
  frequency (1/1024 appends, amortised) against hole size.
- **FULL synchronous**: every flush fsyncs the WAL. Correctness of the
  lease invariant and of "flush returned ⇒ durable" is worth more than
  the µs NORMAL would save at this batching granularity; if profiling
  ever shows flush fsync dominating, NORMAL + accepting lease rollback
  only on *power* loss is the documented escape hatch.
- **One connection = reads serialise with writes.** Q5 (a multi-thousand
  row payload read) holds the mutex for its duration and delays an append
  batch behind it. Bounded and rare (path is fetched on demand, not in
  SSE loops); a future read-only second connection under WAL would lift
  it, but that is outside the stated one-connection constraint.
- **Status taxonomy is free text** (`running/done/failed/killed/…`):
  no CHECK constraint, so new job kinds/states don't need a schema change.
  The price is that the kernel, not the DB, owns the vocabulary.
- **Holes in `idx_events_session`**: none — the index is over existing
  rows only; holes exist only in the id space, which no query enumerates.
## 5. Why this is optimal (vs the alternatives rejected)

Measured on the canonical bench (100 sessions, 20,000 events × ~4 KiB,
3 sessions × 3000 events; `bun docs/design/session-schema/team-b/bench.ts`,
one run on the bench machine — medians are machine-relative, the *plans*
are the portable claim):

| query | median_ms | p95_ms | rows |
|---|---:|---:|---:|
| Q1 session_list | 0.041 | 0.081 | 50 |
| Q2 event_page | 0.140 | 0.242 | 100 |
| Q3 since_resume | 0.739 | 1.161 | 500 |
| Q4 stream_since | 0.398 | 0.540 | 500 |
| Q5 path | 11.261 | 13.637 | 2832 |
| Q6 job_tree | 0.033 | 0.040 | 69 |

DB size 101,793,792 bytes for ~82 MB of payload (16 KiB pages; §1), load
304 ms informational. `EXPLAIN QUERY PLAN` (bench output): Q1 scans
`idx_stats_updated` in order + 50 PK session lookups; Q2/Q3 are
`idx_events_session` range scans with a covering-index scalar subquery;
Q4 is a pure PK range scan; Q5 is PK lookups per recursion step; Q6 is one
`idx_jobs_root` range scan. No query sorts except Q5's `ORDER BY depth`
over its own output rows.

Every UI query is then either an index range scan in output order or an
O(rows-returned) PK walk. There is no query whose cost scales with total
history except Q5, whose cost is inherent to returning a 2832-event path
with payloads. Against the alternatives:

1. **Current schema** (text time-ids; `sessions` + correlated subqueries;
   no stats/jobs): Q1 is 100 sessions × (index COUNT + MAX over each
   session's events) per list render; swarm totals don't exist; job tree
   needs payload parsing or session walks. Ids embed `ts_ns`, coupling
   order to the clock the brief forbids as an ordering source. Strictly
   dominated: same log, worse projections (none).
2. **Per-session seq column + DB counter per append** (synthesis B /
   agent-1): correct no-reuse, but one autocommit transaction per append
   (12–69 µs and a WAL page each) to maintain a number that `id` already
   provides per-session as a subsequence. Adds a `UNIQUE(session_id,seq)`
   index (~29 B/row, agent-1) duplicating `idx_events_session`. Block
   leasing (§2.3) keeps its safety proof at 1/1024 the write cost.
3. **In-memory counter seeded from `MAX(id)`** (agent-5): cheapest, and
   would be right if pending ids were never exposed — but they are
   (read-your-writes, heads, SSE `Last-Event-ID`). After a crash the same
   id goes to a different event and a resuming client misses it silently.
   Leasing is exactly this design plus one durable reservation; the
   delta is a handful of lines and 1 tx per 1024 appends.
4. **Seq assigned at flush** (agent-4 `ROW_NUMBER()` / agent-5 fallback):
   pending events have no id until flush, so `parent_id`, `heads`, and
   SSE-before-flush — all current behaviours — break. Rejected by the
   read-your-writes constraint itself.
5. **Triggers maintaining counters/jobs**: per-row (agent-1 measured the
   trigger→sessions variant at 21.4 µs/row vs ~8 µs batched), invisible
   to profiling, and status would have to be parsed from payload in SQL.
   Grouped updates in the flush tx (§2.2) are the same mathematics at
   batch granularity, in reviewable Rust.
6. **WITHOUT ROWID composite PK `(session_id, id)`**: per-session scans
   get marginally nicer, but the global stream (Q4) and path-by-PK then
   need a second global index duplicating the tree, and cross-session
   insertion order (the Q4 order) becomes a merge of 100 ranges. The
   rowid PK is the single B-tree both orderings share.
7. **Payload split out (`events` thin + `payloads` by id)**: makes
   kind-only scans covering, but Q2/Q3/Q4/Q5 — the entire event-reading
   UI — all return payload, so they'd pay a join + second B-tree probe
   per row forever, to optimise queries that don't exist. Revisit only
   if a payload-excluding timeline (e.g. 10k-row virtualised list of
   kinds/timestamps) becomes a requirement; the log/projection split
   already isolates that change to one table.
8. **No jobs projection (derive Q6 from sessions + events at read time)**:
   needs the session tree walk (or `root_session` recursion) plus a
   status source that isn't in sessions. `jobs` pre-pays that walk once
   per spawn, in the flush tx, and Q6 becomes one index range.

The design is the fixed point of the constraints: the log's PK order is
the only order (append, per-session, global, SSE — one mechanism, no
clock, no seq allocator per group); projections are maintained where the
data already is (the flush transaction, grouped); id safety is bought
with the cheapest durability primitive available (one reserved block per
1024 ids, made durable by the same FULL fsync the flush already pays);
and every read in §3 touches only the rows it returns.
