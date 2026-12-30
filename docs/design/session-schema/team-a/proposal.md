# OIR-186 team-a proposal — SQLite-native session storage

Stance (followed, not deviated from): push consistency into SQLite —
constraints, covering/partial indexes, durable counters, denormalized
aggregates maintained in the flush transaction — and keep in-memory state
to a small allocation cache plus the pending queue. Every UI read is one
indexed SQL statement (plus a bounded pending-overlay merge in the Store,
section 2.5). No new dependencies: rusqlite bundled SQLite only.
`schema.sql` is the complete DDL; `bench.ts` executes it verbatim and runs
the canonical dataset (100 sessions, 20,000 events, ~4 KB payloads).

## 1. Schema

### 1.1 Pragmas

| Pragma | Value | Rationale |
|---|---|---|
| `page_size` | 8192 (before any CREATE TABLE) | Canonical payload ~4 KB + row overhead fits one page with no overflow chain (4 KB pages would overflow almost every row); 16 KB wastes more on random path reads. Half-filled pages are the accepted price (sec. 4). |
| `journal_mode` | WAL | One writer + read-only UI readers never block each other; crash-safe. |
| `synchronous` | FULL | Lease safety is absolute only if a committed lease cannot be rolled back by power loss (sec. 2.3). Batched flushes amortize fsync over at least 64 events, so FULL costs ~nothing here. NORMAL is the documented cheaper variant (sec. 4). |
| `foreign_keys` | ON | `sessions.parent_session`, `events.session_id`, `events.parent_id` are real FKs. `sessions.head` and `sessions.spawn_event` deliberately carry **no FK** (sec. 1.2/2.4): in the spawn flow the spawn/fork events are still pending when `create_session` runs its synchronous transaction, so an FK check there would fail. |
| `temp_store` | MEMORY, `cache_size` -16000 (16 MiB), `mmap_size` 256 MiB | Read-heavy observability workload; recursive CTEs and sorts stay in memory. |
| `wal_autocheckpoint` | 1000 | Bounds WAL growth between checkpoints under bursty appends. |
| `busy_timeout` | 5000 | Matches current `open.rs`; serializes a second opener instead of erroring. |
| `application_id`/`user_version` | 18630 / 1 | Stamp only — no migration path (backward compatibility not required). |

### 1.2 Tables

**`counters(name TEXT PK, next_value INTEGER)`** — durable allocation
high-water marks. One row used (`event_id`); per-session leases live on the
session row itself. This table is the only allocation state that survives a
crash, and it only ever moves forward.

**`sessions`** — one row per session (roots and children alike).

| Column | Why |
|---|---|
| `id TEXT PK` | Retains current human/prefix-friendly ids. Event ids go integer (below); session ids are user-visible handles, event ids are cursors. |
| `created_ns`, `updated_ns` | `updated_ns` = last flushed event `ts_ns` (init `created_ns`), maintained by the flusher. This makes Q1 a pure index scan — the current per-row COUNT/MAX subqueries disappear. |
| `cwd, title, agent, name, model, effort` | Carried over from the current schema (UI list/summary/swarm grouping). |
| `status TEXT` | Mutable current job status for child sessions (roots: NULL). Updated synchronously under the writer mutex (job lifecycle transitions are rare, never on the append hot path). Distinct from immutable per-event `events.status`. |
| `parent_session TEXT FK sessions(id)` | Job tree edges (all runtimes: subagent/peer/bash children). |
| `spawn_event INTEGER` (no FK, deliberate) | The parent-stream event that spawned this session. No FK: that event is typically still in the pending queue when `create_session(..., spawn_event=…)` commits synchronously (spawn flow, sec. 2.4), so an immediate or deferred FK check would abort a valid creation. Validity is by construction under the single writer (pending is append-ordered and flushes before/with the events it references). |
| `head INTEGER` (no FK, deliberate), `head_seq INTEGER` | Leaf of the persisted event tree; `head_seq` is highest flushed per-session seq. Pair updated atomically with the batch that appended them. Same no-FK rationale for `head`: a forked child session is created with `head` naming the still-pending fork event. |
| `seq_leased_until INTEGER` | Durable high-water mark of this session seq lease (sec. 2.3). |
| `n_events, tokens_in_total, tokens_out_total, cost_micro_total` | Denormalized aggregates, updated once per touched session per flush (sec. 2.4). `cost_micro` (integer micro-USD) avoids float drift and serves swarm overview. |

Indexes: `idx_sessions_updated (updated_ns DESC, id DESC)` (Q1, stable
tie-break), `idx_sessions_parent (parent_session)` (Q6 recursion, child
listing), `idx_sessions_cwd_created (cwd, created_ns DESC, id DESC)`
(kept from current schema: latest-session-for-cwd).

**`events`** — immutable append-only rows; the table is a rowid table.

| Column | Why |
|---|---|
| `id INTEGER PRIMARY KEY` | Global insertion order = rowid. Leased (sec. 2.3), never clock-derived, never reused. Clusters rows in insertion order, so global SSE stream (Q4) is a sequential PK range scan. |
| `session_id TEXT FK sessions(id)` | Owning session. |
| `seq INTEGER >= 1`, `UNIQUE(session_id, seq)` | Per-session sequence: timeline/SSE cursor inside one session independent of interleaving. The UNIQUE index doubles as order index for Q2/Q3 and a database guarantee against seq reuse. Holes allowed, never assumed dense (`seq > ?` only). |
| `parent_id INTEGER FK events(id)` | Event-tree edge; NULL only for a session first event. |
| `depth INTEGER` | Parent depth + 1, stamped at append from cached head depth. Path queries order by walk depth; `depth` gives UI indentation for free and cross-checks the walk. |
| `ts_ns` | Display metadata only — never identity, never order (no clock dependence). |
| `kind TEXT` | `user/assistant/tool_call/tool_result/agent_spawn/peer_spawn/bash_job/...` |
| `status TEXT` (NULL unless spawn/job) | Status asserted by this event, promoted out of payload at append so job reads never JSON-parse. Partial index below. |
| `plugin_id, tokens_in, tokens_out, cost_micro, tainted` | Current-schema columns; token/cost columns feed session aggregates. |
| `payload BLOB` | JSON document (~4 KB canonical). Inline: every UI event read wants it; a side table would add a join to all of Q2–Q5 for zero benefit at this size. Large offloaded blobs stay in `blobs`. |

Indexes: `UNIQUE(session_id, seq)` (Q2/Q3 + reuse guard),
`idx_events_parent (parent_id)` (children-of-event / branch expansion),
`idx_events_spawn_status (session_id, seq) WHERE status IS NOT NULL`
(small partial index for spawn/job events of a session).
No `ts_ns` index: order is always `seq`/`id`, never the clock.

**`blobs(hash PK, size, data)`, `projects(path PK, added_ns, removed)`,
`mcp_catalog(server, name, ...)`** — carried over unchanged in role from
the current schema (content-addressed payloads, project registry, MCP tool
catalog with the v4–v7 columns folded in directly).

No triggers anywhere: counters are maintained explicitly, once per session
per flush (sec. 5).
## 2. Write path

### 2.1 In-memory state (the whole of it)

State behind the one Mutex (as today): `conn` (the one Connection),
`pending` (VecDeque of Event in append order), `pending_by_id`
(HashMap id-to-index, for the path overlay), `sessions`
(HashMap sid-to-SessCache), `ev_next`/`ev_leased_until` (global id lease
window), `sticky`, `stop`, `deadline`.
SessCache fields: `head`, `head_seq`, `head_depth` (persisted), `next_seq`,
`leased_until` (live lease window), and pending overlay aggregates
`pend_n`, `pend_tok_in`, `pend_tok_out`, `pend_cost`, `pend_updated_ns`.
Reads and appends take the same single mutex (lock order unchanged from
current code), so the overlay needs no extra synchronization.

### 2.2 Append

1. Resolve sid to SessCache (map hit, else one PK SELECT seeding
   head/head_seq/head_depth from `sessions` plus the head event depth).
2. If `next_seq > leased_until` or `ev_next > ev_leased_until`: call
   `flush_locked()` first — its transaction renews the exhausted lease
   block (2.4) — then allocate. Append itself never writes the DB outside
   a flush.
3. `id = ev_next++`, `seq = next_seq++` (both from pre-leased,
   already-durable blocks: visible immediately, reuse impossible).
4. `parent_id = cache head` (pending head if any), `depth = head_depth+1`.
5. `status` promoted from opts for spawn/job kinds, else NULL.
6. Push to pending; advance cache head and pending aggregates;
   `note_append()` applies the existing dynamic timer policy (flush at
   depth cap 256, else earliest deadline in [2 ms, 50 ms]) and notifies
   the flusher. Return the event — id and seq are final.

### 2.3 Id/seq allocation = block leasing against durable counters

- Global: `UPDATE counters SET next_value = next_value + 4096
  WHERE name='event_id' RETURNING next_value - 4096` leases ids
  `[next_value-4096, next_value)`; in-memory `ev_next` walks the block.
- Per-session: `UPDATE sessions SET seq_leased_until =
  seq_leased_until + 256 WHERE id=? RETURNING seq_leased_until - 256`
  leases that session next 256 seqs. A fresh session is created with
  `seq_leased_until = 256` in its creation transaction.
- The lease UPDATE commits (inside a flush transaction) **before** any
  id/seq from the block can be returned to a caller. A crash wastes only
  the unused lease tail — holes, explicitly allowed — and can never
  reissue a number. This answers the Jun 5-way seq research in favour of
  its option B (counter in DB) while keeping in-memory allocation per
  append (amortized lease cost: one row update per 4096 events / per 256
  session-events) and the batched-flush shape. `MAX(seq)+1` reseeding is
  never used (it reissues numbers after a crash loses pending); the
  `UNIQUE(session_id, seq)` constraint is a second line of defence.

### 2.4 Flush (flusher thread or explicit flush)

One `BEGIN IMMEDIATE` transaction, pending in append order:

1. INSERT events with explicit leased ids (parent precedes child because
   append order guarantees a pending parent was pushed earlier):

```sql
INSERT INTO events(id,session_id,seq,parent_id,depth,ts_ns,kind,status,
  plugin_id,tokens_in,tokens_out,cost_micro,tainted,payload)
VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?);
```

2. One aggregate UPDATE per touched session (rolled up in SessCache):

```sql
UPDATE sessions SET head=?, head_seq=?, n_events=n_events+?,
  tokens_in_total=tokens_in_total+?, tokens_out_total=tokens_out_total+?,
  cost_micro_total=cost_micro_total+?, updated_ns=? WHERE id=?;
```

3. Lease renewals for the next batch, only if the live window is nearly
   exhausted (global block 4096 as above; per-session +256 as above).

On success: clear pending, fold pending aggregates into persisted cache
fields. On error: keep pending, set the existing sticky error; nothing is
partially visible outside the transaction. Session creation and
`set_head` stay synchronous immediate transactions (as today); `set_head`
flushes first, then updates head/head_seq with the head depth re-read
into the cache. `create_session` deliberately does **not** flush first:
the spawn flow appends the spawn and fork events (pending, leased ids),
then immediately calls `create_session(spawn_event=<pending id>,
head=<pending fork id>)` in its own immediate transaction — which is
exactly why those two columns carry no FK (sec. 1): no flush-on-create
cost, no constraint the documented flow violates, and the next flush
inserts the referenced events in append order. (The alternative —
dropping the FKs *or* flushing inside create_session — was resolved in
favour of no-FK + no-flush: a forced flush per spawn would add a full
batch transaction to every subagent/peer/bash creation for no integrity
gain under the single writer.)

### 2.5 Read-your-writes (pending overlay — all under the mutex)

- Session row/list/summary: DB row adjusted by SessCache pending fields
  (head, n_events + pend_n, token/cost totals,
  updated_ns = max(db, pend_updated_ns)).
- Event page / since (per session): run the SQL, then append pending
  events of that session with seq > cursor in seq order, truncate to LIMIT.
- Global stream: merge by id (pending is allocation-ordered); SQL page
  first, pending tail appended, truncate.
- Path: walk `pending_by_id` from the leaf to the first persisted
  ancestor, then recursive SQL (3.5) from that ancestor; concatenate.
- Job tree / swarm: sessions are never pending (creation is synchronous);
  only their aggregates overlay as above.
- SSE emission rule: the HTTP layer emits an event to external clients
  only after the flush containing it commits. In-process reads may see
  pending (read-your-writes); external Last-Event-ID values therefore
  always name durable rows. This closes the one reuse hazard if pending
  were streamed pre-commit.

### 2.6 Crash recovery

Pending is memory-only: a crash loses at most the unflushed batch (same
contract as today; explicit flush at turn end makes it durable).
`counters.next_value` and `sessions.seq_leased_until/head_seq` are durable
high-water marks, seeded into caches on open — never `MAX(id)`/`MAX(seq)`
— so unused leased tails become permanent holes. FK/UNIQUE constraints
plus optional `integrity_check` on open verify the rest; counter drift
can only come from a bug and is repairable by one recompute UPDATE per
session (a maintenance scrub, not a read path).

### 2.7 Benchmark load path

`bench.ts` mirrors 2.2–2.4: one global lease (block 32768 covering the
dataset), per-session first-block lease 4096 at session creation,
512-event `BEGIN IMMEDIATE` batches, one aggregate UPDATE per touched
session per batch. Load time is informational (~0.35 s).

## 3. Read path SQL (all UI queries)

`?` are bound parameters. Q1–Q6 are byte-identical to `bench.ts`.

**Q1 session_list** — top 50 by last activity:

```sql
SELECT id,title,n_events,updated_ns,tokens_in_total,tokens_out_total,
       parent_session,spawn_event,agent,name,model,effort,head
FROM sessions ORDER BY updated_ns DESC, id DESC LIMIT 50;
```

One index scan (`idx_sessions_updated`) + 50 row lookups; the current
schema correlated COUNT/MAX per row is gone because the flusher maintains
the aggregates.

**Q2 event_page** — timeline page after the 1000th event of the longest
session (cursor = that event seq, resolved once via
`... WHERE session_id=? ORDER BY seq LIMIT 1 OFFSET 999`):

```sql
SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload
FROM events WHERE session_id=? AND seq>? ORDER BY seq ASC LIMIT 100;
```

**Q3 since_resume** — per-session SSE resume after its 10th event:

```sql
SELECT id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload
FROM events WHERE session_id=? AND seq>? ORDER BY seq ASC LIMIT 500;
```

Same plan as Q2; Last-Event-ID for a session stream is its `seq`.

**Q4 stream_since** — global SSE resume after the 15000th inserted event:

```sql
SELECT id,session_id,seq,parent_id,ts_ns,kind,tokens_in,tokens_out,payload
FROM events WHERE id>? ORDER BY id ASC LIMIT 500;
```

`id` is the global Last-Event-ID. PK range scan, insertion order.

**Q5 path** — root-to-leaf path of the longest session head
(depth 1,835 rows in the bench):

```sql
WITH RECURSIVE path(id,walk) AS (
  SELECT id,0 FROM events WHERE id=?
  UNION ALL
  SELECT e.parent_id,p.walk+1 FROM events e JOIN path p ON e.id=p.id
  WHERE e.parent_id IS NOT NULL)
SELECT e.id,e.parent_id,e.session_id,e.seq,e.depth,e.ts_ns,e.kind,
       e.tokens_in,e.tokens_out,e.payload
FROM events e JOIN path p ON p.id=e.id ORDER BY p.walk DESC;
```

Each step is a PK lookup; walk DESC yields root-to-leaf with no depth
arithmetic in the client.

**Q6 job_tree** — all descendant jobs of one root (subagent/peer/bash are
distinguished by agent/se.kind; s.status is current job status):

```sql
WITH RECURSIVE descendants(id) AS (
  SELECT id FROM sessions WHERE parent_session=?
  UNION ALL
  SELECT s.id FROM sessions s JOIN descendants d ON s.parent_session=d.id)
SELECT s.id AS job_session_id,se.kind,s.status,s.agent,s.spawn_event,
       s.created_ns,s.updated_ns,s.n_events
FROM descendants d CROSS JOIN sessions s ON s.id=d.id
JOIN events se ON se.id=s.spawn_event
ORDER BY s.created_ns ASC, s.id ASC;
```

**Session summary** (plus overlay, 2.5; aggregates are columns, not
subqueries):

```sql
SELECT id,created_ns,updated_ns,cwd,title,agent,name,model,effort,status,
       parent_session,spawn_event,head,head_seq,n_events,
       tokens_in_total,tokens_out_total,cost_micro_total
FROM sessions WHERE id=?;
```

**Swarm overview** (tokens/cost by agent or model):

```sql
SELECT agent, model, COUNT(*) AS sessions, SUM(n_events) AS events,
       SUM(tokens_in_total) AS ti, SUM(tokens_out_total) AS tok_out,
       SUM(cost_micro_total) AS cost_micro
FROM sessions GROUP BY agent, model ORDER BY cost_micro DESC;
```

Scans the sessions table only (aggregates precomputed).

**Events history cursor pagination / since incremental**: Q2/Q3 shape with
opaque cursor (session_id, seq) per-session or id global; always
`seq > cursor` / `id > cursor`, never OFFSET on the hot path and never
ts_ns comparisons.

**Children of an event / branch expansion**:

```sql
SELECT id,session_id,seq,parent_id,depth,ts_ns,kind,tokens_in,tokens_out,payload
FROM events WHERE parent_id=? ORDER BY seq ASC, id ASC;
```

**Latest session for cwd** (on `idx_sessions_cwd_created`, unchanged from
current code):

```sql
SELECT id,created_ns,updated_ns,cwd,title,head,n_events
FROM sessions WHERE parent_session IS NULL AND cwd=?
ORDER BY created_ns DESC, id DESC LIMIT 1;
```

## 4. Trade-offs

- **Denormalized aggregates can drift** if a writer ever bypasses the
  flusher. Mitigation is structural (single writer, one flush site) plus
  constraints; repair is one recompute UPDATE (2.6). Accepted: every
  alternative (read-time COUNT/MAX, per-row triggers) pays per-read or
  per-row instead of per-flush.
- **Page fill**: 8 KB pages with ~4.1 KB rows run ~50% full: measured
  `db_size_bytes` (main + wal after finalizing statements and
  checkpointing, wal=0) is **137,428,992 bytes** for ~82 MB of payload.
  We measured the 16 KB-page variant on the identical bench at
  104,824,832 bytes — a real 32,604,160-byte (24%) saving — and still
  rejected 16 KB pages: every random PK lookup on the Q5 path then reads
  a 16 KB page to get one ~4 KB row, doubling random-read bytes for the
  one query that is all random lookups, while sequential Q2–Q4 scans gain
  nothing they need. Size is cheap; path latency is the scarce resource.
  (4 KB pages were rejected for overflow chains, sec. 5.)
- **`synchronous=FULL`** costs one fsync per flush transaction, amortized
  over the batch (at least 64–256 events). `NORMAL` would be faster on
  the margin but a power-loss rollback of a lease transaction could
  reissue ids — the one failure leasing exists to prevent. FULL keeps
  the guarantee absolute; NORMAL remains a documented one-line variant.
- **Lease waste**: up to 4095 global ids / 255 seqs per session per crash,
  plus per-session holes after forks (`set_head` backwards). Holes are
  harmless by contract (`>` cursors only).
- **Integer event ids are opaque** to humans (TEXT time-ordered ids in
  the current schema are prettier in logs). Accepted: cursors are opaque
  by design, and integer PKs give clustering, compact indexes, and cheap
  CTE joins. Session ids stay TEXT for the human surface.
- **`sessions.status` vs `events.status` duplication**: deliberate —
  mutable current state vs immutable event history are different facts;
  both are one column each and neither requires JSON parsing.
- **Reads serialize on the writer mutex** when served through the Store
  (required for pending visibility, 2.5). Flush transactions are short
  (at most 256 rows); a future read-only WAL connection can serve
  flushed-only views (e.g. external SSE tap) without touching the writer,
  at the cost of not seeing pending — the emit-after-flush rule already
  makes that view consistent.

## 5. Why this is optimal (vs rejected alternatives)

Measured on the canonical bench (bun, arm64; rerun for your machine):
load ~0.35 s; Q1 0.03 ms/50 rows, Q2 0.07 ms/100, Q3 0.44 ms/500,
Q4 0.39 ms/500, Q5 3.7 ms/1,835 rows (~7 MB payload), Q6 0.01 ms/4;
`db_size_bytes: 137428992 (page_count*page_size=137428992, main=137428992,
wal=0)` after finalizing all statements and `wal_checkpoint(TRUNCATE)` —
every plan is an index SEARCH/SCAN in the EXPLAIN output `bench.ts`
prints; no query scans events to answer an aggregate or a path.

- **Current schema (TEXT ids, correlated aggregates, no seq)** — Q1 pays
  COUNT/MAX per listed row; cursors (LIKE prefix ids, ORDER BY id on
  random ids) are not order cursors at all. Rejected.
- **Per-append counter UPDATE...RETURNING (research option B, no
  leasing)** — correct but puts a DB round-trip (and at FULL an
  fsync-class cost) on every append and breaks the mandated
  append-to-pending-to-batched-flush shape. Leasing keeps B durability
  guarantee with B database-owned counter while allocation stays in
  memory. Rejected as sole mechanism; adopted in amortized form.
- **In-memory counters seeded from MAX(id)/MAX(seq) on open** — the
  crash-reuse window flagged by the 5-way research: pending-visible seqs
  get reissued, and a `seq > N` SSE client silently loses an event.
  Leasing + emit-after-flush closes it. Rejected.
- **Flush-time ROW_NUMBER seq assignment** — pending events have no
  seq/id, so parent_id, heads, and read-your-writes need a second id
  space and a rewrite at flush. Rejected.
- **Drop per-session seq; global id alone** — the close second (one
  fewer allocation). Rejected because session-local cursors ("after its
  10th event", timeline position, per-session SSE resume) become rank
  computations over an interleaved global stream, and fork/backtrack
  semantics lose their natural per-session coordinate. The
  UNIQUE(session_id, seq) index pays for itself in Q2/Q3.
- **Clock-ordered ids / ts_ns orderings** — forbidden by the brief and
  unsound under clock skew anyway. Rejected.
- **Triggers maintaining counters** — looks SQLite-native, but fires per
  row (20,000x in the bench), hides logic from the one writer that could
  batch it, and cannot lease. Explicit per-session UPDATE inside the
  flush is O(touched sessions), visible, and transactional. Rejected.
- **JSON-extracted status** — parses ~4 KB payloads on every job-tree
  read. Promoting status at append is free and indexable. Rejected.
- **Side payload table / blob offload for all events** — extra join on
  Q2–Q5 and split transactions for payloads that fit a page. `blobs`
  remains for genuinely large content. Rejected.
- **Covering index duplicating payload** — indexes storing 4 KB blobs
  would exceed table size and slow every insert. The (session_id, seq)
  index covers everything except payload, fetched by sequential scan.
  Rejected.
- **4 KB pages** — overflow chains for ~4 KB rows; **16 KB pages** —
  measured 104,824,832 bytes vs 137,428,992 at 8 KB on the identical
  bench (32,604,160 bytes, 24%, smaller), but rejected: 16 KB pages
  double the bytes fetched per random PK lookup (the whole Q5 path is
  random lookups) to save space that costs nothing at this scale. 8 KB
  is the measured middle; see the page-fill bullet in sec. 4.

In short: one writer mutex and one pending queue (unchanged hard
constraints), allocation made crash-proof by durable block leases,
consistency pushed into constraints and flush-transaction aggregates,
and every UI query reduced to a single indexed statement whose plan the
bench prints. Nothing in memory is authoritative except the pending
batch itself; the database alone can reconstruct allocation state after
any crash.
