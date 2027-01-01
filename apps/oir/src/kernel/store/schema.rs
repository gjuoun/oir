pub(super) const SCHEMA: &str = r"
PRAGMA page_size = 16384;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -16000;
PRAGMA mmap_size = 268435456;
PRAGMA journal_size_limit = 16777216;
PRAGMA wal_autocheckpoint = 1000;
PRAGMA busy_timeout = 5000;
BEGIN;
PRAGMA application_id = 18630;
PRAGMA user_version = 2;
CREATE TABLE counters (
  name       TEXT PRIMARY KEY,
  next_value INTEGER NOT NULL CHECK (next_value >= 1)
);
INSERT INTO counters(name, next_value) VALUES ('event_id', 1);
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
  parent_session  TEXT REFERENCES sessions(id),
  spawn_event     INTEGER,
  head            INTEGER,
  head_seq        INTEGER NOT NULL DEFAULT 0 CHECK (head_seq >= 0),
  seq_leased_until INTEGER NOT NULL DEFAULT 0 CHECK (seq_leased_until >= 0),
  n_events        INTEGER NOT NULL DEFAULT 0 CHECK (n_events >= 0),
  tokens_in_total INTEGER NOT NULL DEFAULT 0,
  tokens_out_total INTEGER NOT NULL DEFAULT 0,
  cost_micro_total INTEGER NOT NULL DEFAULT 0,
  root_session    TEXT NOT NULL,
  profile         TEXT NOT NULL DEFAULT 'default'
);
CREATE INDEX idx_sessions_updated ON sessions(updated_ns DESC, id DESC);
CREATE INDEX idx_sessions_parent ON sessions(parent_session);
CREATE INDEX idx_sessions_cwd_created ON sessions(cwd, created_ns DESC, id DESC);
CREATE TABLE events (
  id          INTEGER PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id),
  seq         INTEGER NOT NULL CHECK (seq >= 1),
  parent_id   INTEGER REFERENCES events(id),
  depth       INTEGER NOT NULL DEFAULT 0 CHECK (depth >= 0),
  ts_ns       INTEGER NOT NULL,
  kind        TEXT NOT NULL,
  job_status  TEXT,
  job_ref     INTEGER REFERENCES events(id),
  tokens_in   INTEGER NOT NULL DEFAULT 0 CHECK (tokens_in >= 0),
  tokens_out  INTEGER NOT NULL DEFAULT 0 CHECK (tokens_out >= 0),
  cost_micro  INTEGER NOT NULL DEFAULT 0,
  tainted     INTEGER NOT NULL DEFAULT 0 CHECK (tainted IN (0, 1)),
  payload     BLOB NOT NULL,
  UNIQUE (session_id, seq)
);
CREATE INDEX idx_events_parent ON events(parent_id);
CREATE INDEX idx_events_job_status ON events(session_id, seq) WHERE job_status IS NOT NULL;
CREATE INDEX idx_events_job_ref ON events(job_ref, id) WHERE job_ref IS NOT NULL;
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
CREATE TABLE jobs (
  spawn_event_id INTEGER PRIMARY KEY REFERENCES events(id),
  root_session   TEXT NOT NULL,
  parent_session TEXT NOT NULL,
  session_id     TEXT REFERENCES sessions(id),
  kind           TEXT NOT NULL,
  agent          TEXT NOT NULL DEFAULT '',
  name           TEXT NOT NULL DEFAULT '',
  status         TEXT NOT NULL DEFAULT 'running',
  created_ns     INTEGER NOT NULL,
  updated_ns     INTEGER NOT NULL,
  ended_ns       INTEGER,
  n_events       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_jobs_root ON jobs(root_session);
CREATE INDEX idx_jobs_session ON jobs(session_id);
COMMIT;
PRAGMA journal_mode = WAL;
";
