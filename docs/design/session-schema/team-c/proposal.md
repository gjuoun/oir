# team-c — minimal / first-principles session storage

**Thesis: delete `seq`, delete text ids, delete every index and column that no UI query needs.**
Two tables, three indexes. The events `INTEGER PRIMARY KEY` (rowid) is the only sequence in
the system — global and per-session cursors are the same key. Session aggregates
(`n_events`, token totals, `updated_ns`, `head`) are denormalized onto `sessions` in the
*same* flush transaction that inserts the events, one `UPDATE` per touched session per
flush, so the session list and swarm overview never scan `events`.

This deviates from the synthesis recommendation (in-DB per-session `head_seq` counter,
2026-12-30 seq-elegance) on one point — see §4/§5: a stored per-session seq is redundant
when the global rowid already orders every session's events, and the crash-reuse window
that made the counter attractive is closed by a cheaper contract (cursors are only ever
issued for flushed rows; §2.5).

## 1. Schema

Full executable DDL: `schema.sql` (pragmas + 2 tables + 3 indexes).
`mcp_catalog` / `blobs` / `projects` are orthogonal to session storage and to every UI
query; they are omitted here, not redesigned. If retained they stay verbatim — nothing in
this design depends on them.

### 1.1 `sessions` — one row per session, aggregates maintained at flush

| column | type | why it exists (which query) |
|---|---|---|
| `id` | INTEGER PK | rowid; compact FK target in `events.session_id`, `parent_session`, `spawn_event` (all int, no text joins) |
| `created_ns` | INTEGER NOT NULL | display + deterministic tie-breaks only; **never** an ordering key for events |
| `updated_ns` | INTEGER NOT NULL | Q1 ordering ("last activity"); maintained at flush = last appended event's `ts_ns` |
| `head` | INTEGER NULL | path-by-head anchor (Q5); NULL = empty session |
| `cwd`, `title` | TEXT | session list / summary display |
| `parent_session` | INTEGER NULL | job tree (Q6), children listing; NULL = root |
| `spawn_event` | INTEGER NULL | the parent-session event that spawned this session (Q1, Q6) |
| `agent`,`name`,`model`,`effort` | TEXT NULL | Q1/Q6 display; `model` doubles as the swarm-overview grouping key (§3.7) |
| `n_events`,`tok_in`,`tok_out` | INTEGER NOT NULL DEFAULT 0 | Q1 aggregates, session summary, swarm totals — read off this row, zero event scans |

### 1.2 `events` — one immutable row per event; the rowid is the sequence

| column | type | why |
|---|---|---|
| `id` | INTEGER PRIMARY KEY | **is** the global seq and the per-session seq (per-session order = `id` order filtered by `session_id`, because appends are serialized by the single writer). Cursor for Q2/Q3/Q4. No second seq column to keep in sync, no counter table. |
| `session_id` | INTEGER NOT NULL | per-session queries (Q2/Q3) via `idx_events_session` |
| `parent_id` | INTEGER NULL | event tree; path walk is a PK lookup chain (Q5) — no parent index needed for upward walks |
| `ts_ns` | INTEGER NOT NULL | display / `updated_ns` source only; never id, never order (clock-skew proof) |
| `kind` | TEXT NOT NULL | UI filtering/display; ~8-12 bytes on a ~4 KB row — a kind lookup table would save <0.3% and cost a join on every read |
| `tokens_in`,`tokens_out` | INTEGER NOT NULL DEFAULT 0 | per-event display (Q2/Q3); totals live on `sessions` |
| `payload` | BLOB NOT NULL | opaque JSON bytes as appended; storage does not parse it (status extraction in Q6 is a read-side `json_extract` over ≤ #jobs rows) |

Dropped vs current schema, deliberately: text event ids (`e_<ts><rand>` — 26-byte PKs,
text secondary indexes, clock-derived uniqueness), `plugin_id` and `tainted` (no listed UI
query filters on them; both are payload-declared facts — re-add a column only when a query
needs it, which costs nothing given no backward-compatibility requirement), separate `seq`,
all FKs (the single writer is the integrity enforcer; FK checks on the hot insert path buy
nothing the append path doesn't already guarantee, and `spawn_event` legitimately points at
a still-pending event at session-creation time, which an immediate FK would reject).

### 1.3 Indexes — exactly three, each forced by a named query

| index | serves | why this shape |
|---|---|---|
| `events(session_id, id)` | Q2, Q3, per-session history/since | rows arrive in `id` order inside a session, so this is a range scan + PK-ordered output, no sort. Payload cols are *not* in the index (4 KB payloads in an index = write amplification on every insert for a covering benefit only list-style queries get). |
| `sessions(updated_ns DESC, id DESC)` | Q1 | index-ordered `LIMIT 50`, no sort over sessions. `sessions` is tiny vs `events`, but the index is nearly free and makes Q1 O(50). |
| `sessions(parent_session, created_ns, id) WHERE parent_session IS NOT NULL` | Q6 recursion, children listing | partial index: excludes the root rows that are never looked up by parent. |

No index on `events(parent_id)`: the only tree query (path-by-head) walks *upward* by PK.
Children-of-event listing, if the panel ever needs it, is `WHERE parent_id=?` over one
session's events via `idx_events_session` — bounded by session size, no standing index.
No index on `ts_ns`/`kind`: nothing orders or filters by them (ordering by time is exactly
the clock dependence this design removes).

### 1.4 Pragmas — each tied to a property, none decorative

| pragma | value | rationale |
|---|---|---|
| `page_size` | 16384 | payloads are ~4 KB: 3-4 events pack per page (~75-98% fill, no overflow chains) instead of 1 event + overflow at 4 KB or 1-2/page at 8 KB (measured: 102 MB vs 131 MB DB at 8 KB, same queries). Set before table creation on the fresh DB. |
| `journal_mode` | WAL | single writer + UI readers: readers never block the flusher and vice-versa; crash recovery is SQLite's home turf. |
| `synchronous` | NORMAL | WAL's recommended setting; durable across process crash (the threat model — power loss can lose the last committed flush batch, which is holes-OK territory; pending is volatile anyway). Also what makes the seq-research's per-append counter cost moot: we do zero per-append DB writes. |
| `cache_size` | -16000 (16 MB) | indexes + session rows stay resident; 4 KB payload pages stream through. Current `-8` (8 KiB) forces re-reads of `idx_events_session` interior pages on every query. |
| `mmap_size` | 256 MB | read-mostly panel workload; zero-copy page access for the read path. Harmless when the file is smaller. |
| `temp_store` | MEMORY | recursive CTEs / sorts in Q5/Q6 spill nothing. |
| `auto_vacuum` | NONE | append-only workload (no deletes in any UI query); vacuum bookkeeping is pure overhead. |
| `foreign_keys` | OFF | see §1.2 — integrity by construction in the single writer, not per-row checks. |
| `journal_size_limit` | 16 MB | caps WAL growth between checkpoints; unchanged from current schema. |

Estimated overhead vs raw payload bytes: `events` row overhead ~30 B/row + one
`(session_id,id)` index entry ~12 B/row — ~1% on 4 KB payloads — plus page-fill loss
(3 x ~4.1 KB rows in a 16 KB page ≈ 76% average fill). Measured end-to-end in §5:
102 MB DB for ~82 MB of payloads, i.e. fill loss dominates and row/index overhead is
secondary. Sessions/indexes are small next to 20,000 x 4 KB of payload. This is close to
the floor for any design that keeps payload in SQLite; §5 compares the alternatives.
## 2. Write path

Constraints honored literally: one connection, one `Mutex<State>`, one flusher thread,
append touches memory only, flush is one `BEGIN IMMEDIATE` transaction, ids/seqs have no
clock dependence, holes are allowed, read-your-writes via pending overlay.

### 2.1 In-memory state (the whole write side)

```rust
struct State {
    conn: Connection,
    pending: Vec<PendingEvent>,                // append order == id order
    heads: HashMap<i64, Option<i64>>,          // session_id -> head (overlay; miss = read sessions.head)
    pending_delta: HashMap<i64, Delta>,        // sid -> {n, tok_in, tok_out, last_ts, last_id} for pending tail
    pending_by_id: HashMap<i64, usize>,        // event id -> index in pending (path overlay, §2.4)
    next_id: i64,                              // seeded at open, §2.5
    sticky: Option<String>,                    // first flush error, latched (unchanged from current code)
    stop: bool, deadline: Option<Instant>,
}
struct PendingEvent { id: i64, session_id: i64, parent_id: Option<i64>, ts_ns: i64,
                      kind: String, tokens_in: i64, tokens_out: i64, payload: Vec<u8> }
```

`pending_delta` is maintained incrementally in `append` (O(1)), replacing the current
`overlay_session` which rescans all pending on every read.

### 2.2 `append(sid, kind, payload, opts) -> Event` — memory only, no SQL

```rust
let st = &mut *lock();
if st.sticky.is_some() { return Err(..) }
let (sid, head) = st.resolve_head(sid)?;       // heads cache, else SELECT head FROM sessions WHERE id=?1
let id = st.next_id; st.next_id += 1;          // THE allocation: one increment. No UPDATE...RETURNING, no clock.
let ev = PendingEvent { id, session_id: sid, parent_id: head, ts_ns: now_ns(), .. };
// explicit-branch appends pass opts.parent instead of `head`; head still advances to `id`
st.pending_by_id.insert(id, st.pending.len());
st.pending.push(ev);
st.heads.insert(sid, Some(id));
let d = st.pending_delta.entry(sid).or_default();  // O(1)
d.n += 1; d.tok_in += ev.tokens_in; d.tok_out += ev.tokens_out; d.last_ts = ev.ts_ns; d.last_id = id;
if st.pending.len() >= CAP { st.flush_locked()?; } else { tighten_deadline(delay_ms(st.pending.len())); notify_flusher(); }
Ok(ev)
```

Read-your-writes falls out for free: pending ids are strictly greater than every flushed
id (monotonic `next_id`, flush drains in order), so any merged read is DB rows
followed by the pending tail in `Vec` order.

### 2.3 `flush()` — one `BEGIN IMMEDIATE`, batch insert + one UPDATE per touched session

```rust
fn flush_locked(&mut self) -> Result<()> {
    if pending.is_empty() { deadline = None; return Ok(()) }
    let tx = conn.transaction_with_behavior(Immediate)?;   // BEGIN IMMEDIATE
    { let mut ins = tx.prepare_cached(
        "INSERT INTO events(id,session_id,parent_id,ts_ns,kind,tokens_in,tokens_out,payload)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")?;
      for ev in &pending { ins.execute(params![ev.id, ev.session_id, ev.parent_id, ev.ts_ns,
              ev.kind, ev.tokens_in, ev.tokens_out, ev.payload])?; } }
    { let mut upd = tx.prepare_cached(
        "UPDATE sessions SET head=?1, n_events=n_events+?2, tok_in=tok_in+?3,
              tok_out=tok_out+?4, updated_ns=?5 WHERE id=?6")?;
      for (sid, d) in &pending_delta { upd.execute(params![d.last_id, d.n, d.tok_in, d.tok_out, d.last_ts, sid])?; } }
    tx.commit()?;
    pending.clear(); pending_by_id.clear(); pending_delta.clear(); deadline = None;
    Ok(())
    // on Err: tx rolls back, pending retained verbatim, sticky latched — retry is idempotent
    // because ids are already assigned and the batch is one transaction.
}
```

Write amplification per flush: `|pending|` event inserts + `|touched sessions|` row updates.
The sessions `UPDATE` is *not* extra work invented for aggregates — current code already
updates `sessions.head` per touched session in the same transaction; `n_events`/`tok_*`/
`updated_ns` ride along in that same row write (same page, already dirtied). This is the
entire cost of making Q1 aggregate-free, and it is ~zero marginal bytes.

`create_session` stays synchronous (one small INSERT, `n_events=0…`, `head`=opts.head for
forks). `set_head` flushes first, validates `(id, session_id)` scoping, updates only
`sessions.head` + cache — aggregates are append-history, not head-history, so a head move
must not rewrite them.

### 2.4 Read-your-writes overlay for `path`

Walk from leaf: while `pending_by_id` contains `cur`, step to that event's `parent_id`
(O(1) per step, vs current reverse linear scan); the first non-pending ancestor is handed
to the SQL recursive CTE (§3.5). Session reads overlay `heads` + `pending_delta` onto the
DB row (§3.1/§3.2).

### 2.5 Crash recovery — and the one honest caveat, with its contract

On open: `next_id = SELECT COALESCE(MAX(id),0)+1 FROM events` (one PK-tail read);
`heads`/`pending_delta` start empty and repopulate lazily from `sessions` rows.
WAL recovery, torn-transaction rollback, and partial-flush atomicity are SQLite's —
unchanged from current code. There is no seq counter to reseed, drift, or reconcile:
**there is no seq.**

Caveat (the seq-research's divergence point, faced directly): ids handed out to pending
events are *volatile handles*. A crash before flush discards the whole pending queue
atomically, and those ids may be reissued to different events after restart.
This is safe **iff** a pending id never becomes a durable cursor — and the design
guarantees that structurally, not by convention:

- The SSE/HTTP read path serves **flushed rows only**. `Last-Event-ID` is minted by
  querying `events` (Q3/Q4 SQL below); pending events reach SSE readers only after the
  flush that persists them, at which point their ids are durable and never reused
  (seeded from `MAX(id)` = beyond every committed id). `id > cursor` therefore can
  neither skip nor duplicate a committed event, holes from rolled-back flushes included.
- In-process reads (the agent loop reading its own conversation) may see pending ids,
  but that process dies with the pending queue; nothing outside the process can hold
  a pending id as a resume token.
- The one cross-boundary leak to police: HTTP handlers that return `sessions.head`
  from the overlay. Rule: **external reads flush first** (`flush_locked` is already
  O(pending) and typically a no-op), or equivalently serve the DB row. Internal
  `path()`/`get_session()` keep the overlay. State this in the API layer, once.

Cost of the rejected alternative (persist-before-expose, agent-1's counter table or a
leased block via `PRAGMA user_version`): one extra table or a header-field hack, plus a
committed write per block allocation, to protect a boundary the SSE contract already
closes. §5 revisits this.
## 3. Read path — SQL for every UI query

All reads run on the same single connection under the mutex (current architecture);
WAL makes these safe against the flusher's transactions. Bound parameters are shown
as `?`. Pending-overlay rule (§2.4) applies to Q1/Q2/Q3/Q5 when serving in-process
reads: append the session's pending tail (ids are all greater, order preserved) / add
`pending_delta`. External HTTP/SSE reads flush first (§2.5) and run the SQL as-is.

### 3.1 Session list (Q1) — aggregates over all sessions

```sql
SELECT id, title, n_events, updated_ns,
       tok_in AS tokens_in_total, tok_out AS tokens_out_total,
       parent_session, spawn_event, agent, name, model, effort, head
FROM sessions
ORDER BY updated_ns DESC, id DESC
LIMIT 50;
```
Served by `idx_sessions_updated` + rowid lookups on 50 tiny rows. No `events` access at all —
this is the payoff for §2.3's denormalization. (Current schema needs two correlated
subqueries per listed session: `COUNT(*)` and `MAX(ts_ns)` over `events`.)

### 3.2 Session summary (single session)

```sql
SELECT id, cwd, title, created_ns, updated_ns, head, n_events,
       tok_in AS tokens_in_total, tok_out AS tokens_out_total,
       parent_session, spawn_event, agent, name, model, effort
FROM sessions WHERE id = ?;
```
One PK lookup. Children of a session (for the summary's job strip):
`SELECT … FROM sessions WHERE parent_session = ? ORDER BY created_ns, id;`
via `idx_sessions_parent`.

### 3.3 Events history — cursor pagination (Q2)

```sql
-- first page:  SELECT … WHERE session_id=? ORDER BY id LIMIT 101;
-- next pages:  … WHERE session_id=? AND id>?last_seen_id ORDER BY id LIMIT 100;
SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload
FROM events WHERE session_id = ? AND id > ? ORDER BY id LIMIT 100;
```
The cursor is the last returned `id` — opaque to the client, stable under concurrent
appends (new events land after it), immune to clock skew. "After its 1000th event" is a
client-side derivation (`… AND id > (SELECT id FROM events WHERE session_id=? ORDER BY id LIMIT 1 OFFSET 999)`)
used by the bench to *find* the Q2 cursor, never by the production read path.

### 3.4 Since / SSE resume, per-session (Q3) and global (Q4)

```sql
-- Q3: per-session Last-Event-ID
SELECT id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload
FROM events WHERE session_id = ? AND id > ? ORDER BY id LIMIT 500;
-- Q4: global stream resume (one panel-wide SSE feed)
SELECT id, session_id, parent_id, ts_ns, kind, tokens_in, tokens_out, payload
FROM events WHERE id > ? ORDER BY id LIMIT 500;
```
Q4 is a pure PK range scan — the property a per-session seq cannot give you (global
resume would need a second key or a merge). Holes (rolled-back flushes,
discarded pending) are skipped naturally by `>`.
### 3.5 Path by head — event tree, root-to-leaf (Q5)

```sql
WITH RECURSIVE p(id, depth) AS (
  SELECT id, 0 FROM events WHERE id = ?leaf AND session_id = ?sid
  UNION ALL
  SELECT e.parent_id, p.depth + 1 FROM events e JOIN p ON e.id = p.id
  WHERE e.parent_id IS NOT NULL
)
SELECT e.id, e.session_id, e.parent_id, e.ts_ns, e.kind, e.tokens_in, e.tokens_out, e.payload
FROM events e JOIN p USING (id)
ORDER BY p.depth DESC;
```
Each step is a PK lookup; session scoping in the anchor makes a stale/foreign leaf id
return empty instead of another session's chain (the §2.5 reuse-safety property).
Pending tail: prepend by walking `pending_by_id` first (§2.4).

### 3.6 Job tree — descendants of a root (Q6)

```sql
WITH RECURSIVE tree(id, depth) AS (
  SELECT id, 0 FROM sessions WHERE id = ?root
  UNION ALL
  SELECT s.id, tree.depth + 1 FROM sessions s JOIN tree ON s.parent_session = tree.id
)
SELECT s.id, e.kind AS kind, json_extract(e.payload, '$.status') AS status,
       s.agent, s.spawn_event, s.created_ns, s.updated_ns, s.n_events
FROM tree
JOIN sessions s ON s.id = tree.id
LEFT JOIN events e ON e.id = s.spawn_event
WHERE tree.depth > 0
ORDER BY tree.depth, s.created_ns, s.id;
```
`idx_sessions_parent` serves each recursion step; the spawn-event join is one PK lookup
per job (jobs are few; payloads are 4 KB but only the status field is read). `kind` comes
from the spawn event itself, so subagent/peer/bash classification needs no enum table —
`agent` on the session says the same thing in the other direction. Nested depth (a
subagent spawning its own) works unchanged: the recursion is over `sessions`, not kinds.

### 3.7 Swarm overview (tokens / cost)

```sql
SELECT COUNT(*) AS sessions, SUM(n_events) AS events,
       SUM(tok_in) AS tokens_in_total, SUM(tok_out) AS tokens_out_total
FROM sessions;
SELECT model, COUNT(*) AS sessions, SUM(tok_in) AS tokens_in_total, SUM(tok_out) AS tokens_out_total
FROM sessions GROUP BY model;
```
Cost = tokens x client-side rate card keyed by `model` — storage keeps the countable
facts; pricing changes must not rewrite history rows. A time-windowed variant
(`WHERE updated_ns > ?`) rides `idx_sessions_updated`. Per-event token drill-down uses
`idx_events_session` as in §3.3.
## 4. Trade-offs (stated plainly)

1. **Denormalized aggregates can drift if a flush path forgets them** — mitigated by
   construction: there is exactly one flush path, and `pending_delta` is cleared only
   after commit. The failure mode (wrong counts) is visible and recomputable
   (`UPDATE sessions SET n_events=(SELECT COUNT(*) FROM events WHERE session_id=sessions.id)…`)
   in one maintenance statement; the failure mode it replaces (Q1 scanning all events per
   list render) is paid on every read forever.
2. **Pending ids are volatile** (§2.5). Accepted deliberate: the protection boundary is
   "cursors are minted from flushed rows + external reads flush first", which costs zero
   writes on the hot path. The alternative (persisted counter/block lease) costs a table
   and a committed write per block allocation to defend a case the contract already excludes.
3. **Integer session/event ids are less self-describing than `s_…`/`e_…` text ids** in raw
   dumps. Accepted: UIs render `title`/`name`, logs are machine-read; 8-byte vs 26-byte
   keys on every index and FK column is the bigger sin at 4 KB x 20k scale. No backward
   compatibility is required, so nothing external parses these ids.
4. **`sessions` row updates at flush contend with Q1 reads** — same WAL single-writer
   reality as today's `head` update; reads are snapshot-isolated and never block.
   Flush frequency (dynamic 2-50 ms timer) bounds staleness of every read path equally.
5. **No FK enforcement**: a bug in append logic can write a dangling `parent_id`/
   `spawn_event`. Same writer, same fix point; the recursive queries degrade to a
   truncated path rather than erroring, which the panel can surface. FK `ON` would also
   break pending-spawn session creation (§1.2).
6. **Payload stays inline, uncompressed.** At 16 KB pages a ~4 KB payload packs 3-4
   events per page with no overflow chain; blob-splitting (current `blobs` pattern) would
   add a join per event read to save space only if payloads deduplicate — bench payloads
   (and real tool outputs) mostly don't. Revisit only with deduplication evidence.
7. **`updated_ns` ordering trusts `ts_ns` for display order of *sessions*** (not events):
   a skewed clock reorders the session list, never loses/duplicates an event cursor.
   Event order — the correctness-critical order — is clock-free.

## 5. Why this is optimal (vs the alternatives rejected)

**vs per-session `seq` + DB counter (synthesis recommendation B).** B answers "how is a
per-session seq maintained" elegantly, but first principles ask why it exists. Every
consumer of seq wants *order + resume cursor within a session*; the global rowid filtered
by `session_id` provides both, with no counter row, no `UPDATE…RETURNING` per append
(69 µs FULL / 12 µs NORMAL per the research's own measurements — on the append hot path,
forever), and no MAX-reseed branch. B's one real advantage — ids/seqs that survive being
exposed *before* flush — is bought back in §2.5 by minting cursors only from flushed rows,
at zero steady-state cost. And B cannot serve Q4 (global resume) without a second key;
the rowid serves Q3 and Q4 with one column. Occam: one monotonic key total.

**vs per-session seq assigned at flush (`MAX+ROW_NUMBER()`, agent-4).** Zero append cost,
but pending events have no seq — breaking read-your-writes cursors (§2.4 needs a stable
per-session position for pending), and flush must compute assignments over the batch
anyway. Our flush assigns ids at append for one increment; equal simplicity, strictly
more capable.

**vs current text time-ordered ids (`e_<ts_ns:016x><rand>`).** Clock-derived uniqueness
violates the no-clock-dependence constraint in spirit (same-ns + rand collision handling,
skewed clocks ordering events wrong — Q3-as-`id>cursor` over text ids is only safe while
the clock is monotonic). Text PKs also triple index-entry size vs int64 and make Q4's
global range scan a text comparison. The timestamp+random id exists to be unique without
state; the single writer *is* state, so the uniqueness machinery is redundant.

**vs `WITHOUT ROWID` PK `(session_id, id)` on events.** Saves the secondary index
(§1.3) but globals die: Q4 and bare-id path lookups need `(session_id)` known. Path-by-id
from a bare SSE cursor is a UI requirement (click event → show its path); the secondary
index is ~12 B/row, the cheapest capability in the schema.

**vs no denormalization (compute Q1 from events).** Q1 becomes, per session, `COUNT(*)` +
`SUM` + `MAX(ts_ns)` over `idx_events_session` (index-only if token cols join the index —
bloating every insert instead), x50 rows x every panel poll, and swarm overview becomes a
full events scan. Denormalization moves that cost to flush time where the session row is
already being written for `head` (§2.3) — marginal cost ≈ 24 bytes in an already-dirtied
row. Asymmetric trade, taken.

**vs keeping `plugin_id`/`tainted`/FKs/extra indexes "just in case".** Each unneeded column
is paid per row per write forever; each unneeded index is paid per insert. The minimal set
in §1.3 is exactly the set named by Q1–Q6 + swarm; §3 shows every UI query running on it
with index/PK access only (bench `EXPLAIN QUERY PLAN` confirms: no `SCAN events`, no
sort except Q5's depth sort over its own result and Q6's depth ordering over ≤ #jobs rows).
Anything the panel later needs and this schema lacks is an `ADD COLUMN`/`CREATE INDEX` away —
free, because compatibility is explicitly not required.

**Measured (canonical bench, `bench.ts`, this machine):**

```
load_ms=217.8 events=20000 sessions=100 longest_session=3 leaf=19997
query | median_ms | p95_ms | rows
Q1 session_list  | 0.024 | 0.027 | 50
Q2 event_page    | 0.103 | 0.116 | 100
Q3 since_resume  | 0.603 | 1.096 | 500
Q4 stream_since  | 0.331 | 0.425 | 500
Q5 path          | 5.917 | 6.763 | 3003
Q6 job_tree      | 0.027 | 0.032 | 4
db_size_bytes=101924864 (6221 pages x 16384)
RESULT team-c: ok
```
EXPLAIN QUERY PLAN (same run): Q1 `SCAN sessions USING INDEX idx_sessions_updated`;
Q2/Q3 `SEARCH events USING INDEX idx_events_session (session_id=? AND id>?)`;
Q4 `SEARCH events USING INTEGER PRIMARY KEY (rowid>?)`;
Q5 recursive PK lookup chain (`SEARCH e USING INTEGER PRIMARY KEY`) + temp B-tree for the depth sort over its own 3003 rows;
Q6 recursion via `SEARCH s USING COVERING INDEX idx_sessions_parent` + PK join to the spawn event.
No query scans `events`; the only sorts are over already-bounded result sets (Q5 rows, Q6 jobs).

The load path in the bench *is* the §2.3 flush shape (batched `BEGIN IMMEDIATE`, one
`UPDATE sessions` per touched session per batch), so these numbers price the design as
specified, not a bulk-loader special case. Remaining overhead over raw payload bytes is
page-fill loss at the chosen page size plus ~1% row/index overhead (§1.4) — payloads
themselves are the floor any faithful event store must write, and there is no structural
fat left to remove.