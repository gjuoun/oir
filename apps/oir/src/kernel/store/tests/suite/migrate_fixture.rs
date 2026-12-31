mod suite {
    //! Shared v7 (≤0.0.14) fixture for the OIR-198 migration tests.

    use std::path::Path;

    use rusqlite::{Connection, params};

    use super::super::{migrate_fixture_rows, remove_db, temp_db};

    /// Legacy v7 DDL, pinned against ~/.config/oir/oir.db (Step 1 probe):
    /// TEXT event ids, sessions without aggregates, no counters/jobs tables.
    const V7_DDL: &str = r"
CREATE TABLE sessions (
  id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, head TEXT,
  cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', parent_session TEXT,
  spawn_event TEXT, agent TEXT, name TEXT, model TEXT, effort TEXT);
CREATE TABLE events (
  id TEXT PRIMARY KEY, parent_id TEXT REFERENCES events(id),
  session_id TEXT NOT NULL, ts_ns INTEGER NOT NULL, kind TEXT NOT NULL,
  plugin_id TEXT, tokens_in INTEGER DEFAULT 0, tokens_out INTEGER DEFAULT 0,
  tainted INTEGER DEFAULT 0, payload BLOB NOT NULL);
CREATE INDEX idx_session_parent ON events(session_id, parent_id);
CREATE INDEX idx_events_session ON events(session_id, id);
CREATE TABLE mcp_catalog (
  server TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL,
  schema TEXT NOT NULL, fetched_ns INTEGER NOT NULL,
  expires_ns INTEGER NOT NULL DEFAULT 0, cache_scope TEXT NOT NULL DEFAULT '',
  auth_hash TEXT NOT NULL DEFAULT '', PRIMARY KEY (server, name));
CREATE TABLE blobs (hash TEXT PRIMARY KEY, size INTEGER NOT NULL, data BLOB NOT NULL);
CREATE TABLE projects (path TEXT PRIMARY KEY, added_ns INTEGER NOT NULL,
  removed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX idx_sessions_parent ON sessions(parent_session);
CREATE INDEX idx_sessions_cwd_created ON sessions(cwd, created_ns DESC, id DESC);
PRAGMA user_version = 7;
";

    struct SessionRow {
        id: &'static str,
        created_ns: i64,
        head: Option<&'static str>,
        cwd: &'static str,
        title: &'static str,
        parent: Option<&'static str>,
        spawn: Option<&'static str>,
        agent: Option<&'static str>,
        name: Option<&'static str>,
    }

    fn insert_session(conn: &Connection, s: &SessionRow) {
        let model = if s.agent == Some("finder") { "m1" } else { "" };
        let effort = if s.agent == Some("finder") { "low" } else { "" };
        conn.execute(
            "INSERT INTO sessions(id, created_ns, head, cwd, title, parent_session, \
             spawn_event, agent, name, model, effort) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                s.id,
                s.created_ns,
                s.head,
                s.cwd,
                s.title,
                s.parent,
                s.spawn,
                s.agent,
                s.name,
                model,
                effort
            ],
        )
        .unwrap();
    }

    /// Builds the v7 fixture at path: two roots (one untitled and empty),
    /// one agent child linked by parent_session + spawn_event, one peer
    /// child owning its peer_spawn event (spawn_event NULL, like the
    /// real v7 store), a sessionless bash_job event and an orphan
    /// agent_report. Includes a ts tie and an out-of-order pair.
    pub(crate) fn build_v7_fixture(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(V7_DDL).unwrap();
        let sessions = [
            SessionRow {
                id: "s_root01",
                created_ns: 1_000,
                head: Some("e_r1_11"),
                cwd: "/tmp/legacy",
                title: "legacy root",
                parent: None,
                spawn: None,
                agent: None,
                name: None,
            },
            SessionRow {
                id: "s_root02",
                created_ns: 5_000,
                head: None,
                cwd: "/tmp/legacy2",
                title: "",
                parent: None,
                spawn: None,
                agent: None,
                name: None,
            },
            SessionRow {
                id: "s_child1",
                created_ns: 1_500,
                head: Some("e_c1_02"),
                cwd: "/tmp/legacy",
                title: "find stuff",
                parent: Some("s_root01"),
                spawn: Some("e_r1_06"),
                agent: Some("finder"),
                name: Some("lookup"),
            },
            SessionRow {
                id: "s_peer01",
                created_ns: 1_900,
                head: Some("e_p1_03"),
                cwd: "/tmp/legacy",
                title: "peer helper",
                parent: Some("s_root01"),
                spawn: None,
                agent: Some("peer:helper"),
                name: Some("peerjob"),
            },
        ];
        for s in &sessions {
            insert_session(&conn, s);
        }
        migrate_fixture_rows::insert_rows(&conn);
    }

    #[test]
    fn store_fixture_builds_v7() {
        let path = temp_db("fixture_v7");
        build_v7_fixture(&path);
        {
            let conn = Connection::open(&path).unwrap();
            let uv: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(uv, 7);
            let roots: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sessions WHERE parent_session IS NULL",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(roots, 2);
            let spawned: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sessions WHERE spawn_event IS NOT NULL",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(spawned, 1);
            let events: i64 = conn
                .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
                .unwrap();
            assert_eq!(events, 16);
            for table in ["sessions", "events", "blobs", "projects", "mcp_catalog"] {
                let n: i64 = conn
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                    .unwrap();
                assert!(n > 0, "table {table} is empty");
            }
        }
        remove_db(&path);
    }
}

pub(super) use suite::build_v7_fixture;
