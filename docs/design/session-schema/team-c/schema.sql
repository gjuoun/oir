-- team-c: first-principles minimal schema.
-- Two tables. The events rowid IS the global sequence (no seq column,
-- no text id). Session aggregates are denormalized onto sessions at
-- flush time, so the session list never scans events.
PRAGMA page_size = 16384;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = OFF;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -16000;
PRAGMA mmap_size = 268435456;
PRAGMA auto_vacuum = NONE;
PRAGMA journal_size_limit = 16777216;

CREATE TABLE sessions (
  id             INTEGER PRIMARY KEY,
  created_ns     INTEGER NOT NULL,
  updated_ns     INTEGER NOT NULL,
  head           INTEGER,
  cwd            TEXT NOT NULL,
  title          TEXT NOT NULL DEFAULT '',
  parent_session INTEGER,
  spawn_event    INTEGER,
  agent          TEXT,
  name           TEXT,
  model          TEXT,
  effort         TEXT,
  n_events       INTEGER NOT NULL DEFAULT 0,
  tok_in         INTEGER NOT NULL DEFAULT 0,
  tok_out        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE events (
  id         INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL,
  parent_id  INTEGER,
  ts_ns      INTEGER NOT NULL,
  kind       TEXT NOT NULL,
  tokens_in  INTEGER NOT NULL DEFAULT 0,
  tokens_out INTEGER NOT NULL DEFAULT 0,
  payload    BLOB NOT NULL
);

-- The only events index: per-session timeline / since / cursor paging.
CREATE INDEX idx_events_session ON events(session_id, id);
-- Session list, newest activity first.
CREATE INDEX idx_sessions_updated ON sessions(updated_ns DESC, id DESC);
-- Job-tree recursion + children lookup (partial: roots excluded).
CREATE INDEX idx_sessions_parent ON sessions(parent_session, created_ns, id)
  WHERE parent_session IS NOT NULL;