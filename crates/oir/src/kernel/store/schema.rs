pub(super) const SCHEMA: &str = r"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -1000;
PRAGMA journal_size_limit = 16777216;
CREATE TABLE IF NOT EXISTS sessions (
  id          TEXT PRIMARY KEY,
  created_ns  INTEGER NOT NULL,
  head        TEXT,
  cwd         TEXT NOT NULL,
  title       TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS events (
  id          TEXT PRIMARY KEY,
  parent_id   TEXT REFERENCES events(id),
  session_id  TEXT NOT NULL,
  ts_ns       INTEGER NOT NULL,
  kind        TEXT NOT NULL,
  plugin_id   TEXT,
  tokens_in   INTEGER DEFAULT 0,
  tokens_out  INTEGER DEFAULT 0,
  tainted     INTEGER DEFAULT 0,
  payload     BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_session_parent ON events(session_id, parent_id);
CREATE INDEX IF NOT EXISTS idx_events_session ON events(session_id, id);
CREATE TABLE IF NOT EXISTS mcp_catalog (
  server      TEXT NOT NULL,
  name        TEXT NOT NULL,
  description TEXT NOT NULL,
  schema      TEXT NOT NULL,
  fetched_ns  INTEGER NOT NULL,
  PRIMARY KEY (server, name)
);
";
