-- team-b: append-only event log (sole source of truth) + same-transaction
-- projections (session_stats counters, jobs tree). See proposal.md.
-- Executed verbatim by bench.ts and (in the real Store) by rusqlite on open.

PRAGMA page_size        = 16384;  -- must precede CREATE TABLE on a fresh DB:
                                  -- ~4 KiB rows pack ~3/page (at 8 KiB only 1 fits:
                                  -- 2 x 4.2 KiB > usable page), and never overflow
PRAGMA journal_mode     = WAL;    -- one writer + concurrent HTTP/SSE readers
PRAGMA synchronous      = FULL;   -- flushes are batched, fsync amortises;
                                  -- also makes id-block leases durable (see proposal S2)
PRAGMA foreign_keys     = ON;
PRAGMA busy_timeout     = 5000;
PRAGMA temp_store       = MEMORY;
PRAGMA cache_size       = -16384; -- 16 MiB page cache (was -8): path/SSE scans re-read pages
PRAGMA journal_size_limit = 16777216;
PRAGMA user_version     = 1;

-- Durable allocator state. id_high_water = highest event id ever *reserved*
-- (block lease). Invariant: no id <= id_high_water is ever handed out twice,
-- even for pending ids exposed before a crash; unused leased ids are holes.
CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);
INSERT INTO meta(key, value) VALUES ('id_high_water', 0), ('schema_version', 1);

-- Base session registry. Written synchronously by create_session (not via
-- the pending queue). spawn_event is a soft pointer (plain INTEGER, no FK):
-- a child session is created while its spawn event is still pending, so an
-- FK would reject the legitimate insert; flush-time order guarantees it.
CREATE TABLE sessions (
  id             TEXT PRIMARY KEY,
  created_ns     INTEGER NOT NULL,
  cwd            TEXT NOT NULL,
  title          TEXT NOT NULL DEFAULT '',
  parent_session TEXT REFERENCES sessions(id),
  root_session   TEXT NOT NULL,  -- self for roots; denormalised at creation so
                                 -- descendant/job queries never walk the session tree
  spawn_event    INTEGER,        -- events.id of the parent's spawn event (soft pointer)
  agent          TEXT NOT NULL DEFAULT '',
  name           TEXT NOT NULL DEFAULT '',
  model          TEXT NOT NULL DEFAULT '',
  effort         TEXT NOT NULL DEFAULT ''
);

-- Projection: per-session counters/summary, maintained in the flush
-- transaction from the grouped pending batch. Rebuildable from events
-- (proposal S4). One row per session, created with the session.
CREATE TABLE session_stats (
  session_id        TEXT PRIMARY KEY REFERENCES sessions(id),
  n_events          INTEGER NOT NULL DEFAULT 0,
  tokens_in_total   INTEGER NOT NULL DEFAULT 0,
  tokens_out_total  INTEGER NOT NULL DEFAULT 0,
  cost_micros_total INTEGER NOT NULL DEFAULT 0,
  updated_ns        INTEGER NOT NULL DEFAULT 0,  -- MAX(ts_ns) over appended events, init created_ns
  last_id           INTEGER,  -- highest-id event appended for this session
  head_id           INTEGER,  -- logical tip (last append, or set_head target)
  head_depth        INTEGER NOT NULL DEFAULT -1
);

-- The log. Append-only, immutable. id is the rowid alias: global insertion
-- order, per-session order (subsequence), and every SSE cursor. parent_id < id
-- always (a parent is allocated before its child), so paths are acyclic.
-- job_status/job_ref are the typed form of a spawn/status update: the kernel
-- passes them at append time; payload stays opaque and is never parsed.
CREATE TABLE events (
  id          INTEGER PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id),
  parent_id   INTEGER REFERENCES events(id),
  depth       INTEGER NOT NULL DEFAULT 0,
  ts_ns       INTEGER NOT NULL,
  kind        TEXT NOT NULL,
  job_status  TEXT,
  job_ref     INTEGER REFERENCES events(id),
  tokens_in   INTEGER NOT NULL DEFAULT 0,
  tokens_out  INTEGER NOT NULL DEFAULT 0,
  cost_micros INTEGER NOT NULL DEFAULT 0,
  tainted     INTEGER NOT NULL DEFAULT 0,
  payload     BLOB NOT NULL,
  CHECK (id > 0),
  CHECK (depth >= 0),
  CHECK (parent_id IS NULL OR parent_id < id)
);

-- Projection: one row per spawn/job event, maintained in the flush
-- transaction. root_session is copied from the spawning session at insert,
-- so a whole job tree is one index range scan (Q6), no recursion.
CREATE TABLE jobs (
  spawn_event_id INTEGER PRIMARY KEY REFERENCES events(id),
  root_session   TEXT NOT NULL,
  parent_session TEXT NOT NULL,
  session_id     TEXT REFERENCES sessions(id),  -- child session; NULL for
                                                -- sessionless jobs (e.g. bash)
  kind           TEXT NOT NULL,  -- agent_spawn | peer_spawn | bash_job
  agent          TEXT NOT NULL DEFAULT '',
  name           TEXT NOT NULL DEFAULT '',
  status         TEXT NOT NULL DEFAULT 'running',
  created_ns     INTEGER NOT NULL,
  updated_ns     INTEGER NOT NULL,
  ended_ns       INTEGER,
  n_events       INTEGER NOT NULL DEFAULT 0  -- child session's event count
                                             -- (snapshot at insert, then += per flush)
);

-- Kept from the current schema (write paths unchanged, out of scope here).
CREATE TABLE mcp_catalog (
  server      TEXT NOT NULL,
  name        TEXT NOT NULL,
  description TEXT NOT NULL,
  schema      TEXT NOT NULL,
  fetched_ns  INTEGER NOT NULL,
  expires_ns  INTEGER NOT NULL DEFAULT 0,
  cache_scope TEXT NOT NULL DEFAULT '',
  auth_hash   TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (server, name)
);
CREATE TABLE blobs (
  hash TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  data BLOB NOT NULL
);
CREATE TABLE projects (
  path     TEXT PRIMARY KEY,
  added_ns INTEGER NOT NULL,
  removed  INTEGER NOT NULL DEFAULT 0
);

-- Per-session history, cursors, since (Q2/Q3): range scan in id order.
CREATE INDEX idx_events_session ON events(session_id, id);
-- Children of a node in the event tree (branch enumeration); path itself
-- uses the PK, not this index.
CREATE INDEX idx_events_parent  ON events(parent_id, id);
-- Rebuild/status replay for jobs only; partial so the common case pays ~0.
CREATE INDEX idx_events_job_ref ON events(job_ref, id) WHERE job_ref IS NOT NULL;

-- Q1 session list order (updated_ns DESC) + swarm aggregates over stats.
CREATE INDEX idx_stats_updated   ON session_stats(updated_ns DESC, session_id DESC);
-- Session children / roots / descendants by session tree.
CREATE INDEX idx_sessions_parent ON sessions(parent_session, created_ns, id);
CREATE INDEX idx_sessions_root   ON sessions(root_session, created_ns, id);
CREATE INDEX idx_sessions_cwd    ON sessions(cwd, created_ns DESC, id DESC);

-- Q6 job tree: one range scan per root, already in display order.
CREATE INDEX idx_jobs_root ON jobs(root_session, created_ns, spawn_event_id);
-- session -> its job (flush-time grouped update); unique: one spawn per child.
CREATE UNIQUE INDEX idx_jobs_session ON jobs(session_id) WHERE session_id IS NOT NULL;
-- Swarm overview: currently-running jobs.
CREATE INDEX idx_jobs_running ON jobs(updated_ns) WHERE ended_ns IS NULL;