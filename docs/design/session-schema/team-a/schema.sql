-- team-a schema.sql — SQLite-native session storage (OIR-186)
-- Executed verbatim by bench.ts and (proposed) by Store::open via rusqlite execute_batch.
-- Fresh-database DDL: no migration path (backward compatibility not required).
-- page_size must be set before any CREATE TABLE on a fresh file.

PRAGMA page_size = 8192;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -16000;
PRAGMA mmap_size = 268435456;
PRAGMA journal_size_limit = 16777216;
PRAGMA wal_autocheckpoint = 1000;
PRAGMA busy_timeout = 5000;
PRAGMA application_id = 18630;
PRAGMA user_version = 1;

-- Durable allocation counters. A lease (UPDATE ... RETURNING inside a flush
-- transaction) advances next_value BEFORE any id/seq in the leased block can
-- become visible, so a crash can only waste the unused tail (holes), never
-- reissue an id/seq. See proposal.md section 2.
CREATE TABLE counters (
  name       TEXT PRIMARY KEY,
  next_value INTEGER NOT NULL CHECK (next_value >= 1)
);
INSERT INTO counters(name, next_value) VALUES ('event_id', 1);

-- Sessions. status is the mutable current job status for child sessions
-- (rare, synchronous UPDATE under the writer mutex; NULL for roots),
-- distinct from events.status, the immutable status asserted by a single
-- spawn/job event. Denormalized aggregates (n_events, tokens_in_total,
-- tokens_out_total, cost_micro_total, updated_ns, head, head_seq) are
-- maintained
-- by the flusher in the SAME transaction as the event inserts: one UPDATE per
-- touched session per flush, never per-row triggers and never a
-- COUNT(*)/MAX(ts_ns) subquery on the read path.
-- seq_leased_until is the durable high-water mark of this session's seq lease.
-- head/spawn_event deliberately carry NO foreign key: in the spawn flow
-- (subagent/spawn.rs) create_session runs synchronously while the spawn
-- and fork events it names are still in the pending queue, so an FK check
-- at that COMMIT would fail. The single-writer flush inserts pending
-- events in append order, so the ids are valid by construction; the
-- remaining FKs (parent_session, events.session_id/parent_id) are kept.
CREATE TABLE sessions (
  id              TEXT PRIMARY KEY,
  created_ns      INTEGER NOT NULL,
  updated_ns      INTEGER NOT NULL,
  cwd             TEXT NOT NULL,
  title           TEXT NOT NULL DEFAULT '',
  agent           TEXT,
  name            TEXT,
  model           TEXT,
  effort          TEXT,
  status          TEXT,
  parent_session  TEXT REFERENCES sessions(id),
  spawn_event     INTEGER,
  head            INTEGER,
  head_seq        INTEGER NOT NULL DEFAULT 0 CHECK (head_seq >= 0),
  seq_leased_until INTEGER NOT NULL DEFAULT 0 CHECK (seq_leased_until >= 0),
  n_events        INTEGER NOT NULL DEFAULT 0 CHECK (n_events >= 0),
  tokens_in_total  INTEGER NOT NULL DEFAULT 0,
  tokens_out_total INTEGER NOT NULL DEFAULT 0,
  cost_micro_total INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_sessions_updated ON sessions(updated_ns DESC, id DESC);
CREATE INDEX idx_sessions_parent  ON sessions(parent_session);
CREATE INDEX idx_sessions_cwd_created ON sessions(cwd, created_ns DESC, id DESC);

-- Events. id INTEGER PRIMARY KEY is the global insertion seq (leased, never
-- a clock/id-from-timestamp); seq is the per-session seq (leased per session).
-- UNIQUE(session_id, seq) is both the per-session order index (covering for
-- every timeline/SSE cursor query except payload-bearing ones) and a hard
-- database constraint against seq reuse. The table is a rowid table, so id
-- also clusters rows in insertion order: global-stream scans are sequential.
-- depth = parent depth + 1, maintained at append from the cached head depth;
-- it makes path ordering a plain ORDER BY instead of carrying walk depth.
-- status is promoted out of the payload for spawn/job events only (NULL
-- otherwise) so job-tree reads never JSON-parse payloads.
CREATE TABLE events (
  id          INTEGER PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id),
  seq         INTEGER NOT NULL CHECK (seq >= 1),
  parent_id   INTEGER REFERENCES events(id),
  depth       INTEGER NOT NULL DEFAULT 0 CHECK (depth >= 0),
  ts_ns       INTEGER NOT NULL,
  kind        TEXT NOT NULL,
  status      TEXT,
  plugin_id   TEXT,
  tokens_in   INTEGER NOT NULL DEFAULT 0 CHECK (tokens_in >= 0),
  tokens_out  INTEGER NOT NULL DEFAULT 0 CHECK (tokens_out >= 0),
  cost_micro  INTEGER NOT NULL DEFAULT 0,
  tainted     INTEGER NOT NULL DEFAULT 0 CHECK (tainted IN (0, 1)),
  payload     BLOB NOT NULL,
  UNIQUE (session_id, seq)
);
CREATE INDEX idx_events_parent ON events(parent_id);
CREATE INDEX idx_events_spawn_status ON events(session_id, seq) WHERE status IS NOT NULL;

-- Content-addressed large payloads (unchanged role from current store).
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