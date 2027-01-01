//! Shared v7 (≤0.0.14) fixture for the OIR-198 migration tests.
use super::{remove_db, temp_db};
use rusqlite::Connection;
use std::path::Path;
/// Legacy v7 DDL, pinned against ~/.config/oir/oir.db (Step 1 probe):
/// TEXT event ids, sessions without aggregates, no counters/jobs tables.
const V7_DDL: &str = r"
CREATE TABLE sessions (id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, head TEXT, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', parent_session TEXT, spawn_event TEXT, agent TEXT, name TEXT, model TEXT, effort TEXT);
CREATE TABLE events (id TEXT PRIMARY KEY, parent_id TEXT REFERENCES events(id), session_id TEXT NOT NULL, ts_ns INTEGER NOT NULL, kind TEXT NOT NULL, plugin_id TEXT, tokens_in INTEGER DEFAULT 0, tokens_out INTEGER DEFAULT 0, tainted INTEGER DEFAULT 0, payload BLOB NOT NULL);
CREATE INDEX idx_session_parent ON events(session_id, parent_id);
CREATE INDEX idx_events_session ON events(session_id, id);
CREATE TABLE mcp_catalog (server TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, schema TEXT NOT NULL, fetched_ns INTEGER NOT NULL, expires_ns INTEGER NOT NULL DEFAULT 0, cache_scope TEXT NOT NULL DEFAULT '', auth_hash TEXT NOT NULL DEFAULT '', PRIMARY KEY (server, name));
CREATE TABLE blobs (hash TEXT PRIMARY KEY, size INTEGER NOT NULL, data BLOB NOT NULL);
CREATE TABLE projects (path TEXT PRIMARY KEY, added_ns INTEGER NOT NULL, removed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX idx_sessions_parent ON sessions(parent_session);
CREATE INDEX idx_sessions_cwd_created ON sessions(cwd, created_ns DESC, id DESC);
PRAGMA user_version = 7;
";
/// Two roots (one untitled and empty), one agent child linked by
/// parent_session + spawn_event, and one peer child owning its
/// peer_spawn event (spawn_event NULL, like the real v7 store).
const V7_SESSIONS: &str = r"
INSERT INTO sessions VALUES('s_root01',1000,'e_r1_11','/tmp/legacy','legacy root',NULL,NULL,NULL,NULL,'','');
INSERT INTO sessions VALUES('s_root02',5000,NULL,'/tmp/legacy2','',NULL,NULL,NULL,NULL,'','');
INSERT INTO sessions VALUES('s_child1',1500,'e_c1_02','/tmp/legacy','find stuff','s_root01','e_r1_06','finder','lookup','m1','low');
INSERT INTO sessions VALUES('s_peer01',1900,'e_p1_03','/tmp/legacy','peer helper','s_root01',NULL,'peer:helper','peerjob','','');
";
fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}
/// Builds the complete v7 fixture at `path`.
pub(super) fn build_v7_fixture(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(V7_DDL).unwrap();
    conn.execute_batch(V7_SESSIONS).unwrap();
    insert_rows(&conn);
}
#[test]
fn store_fixture_builds_v7() {
    let path = temp_db("fixture_v7");
    build_v7_fixture(&path);
    {
        let conn = Connection::open(&path).unwrap();
        assert_eq!(count(&conn, "PRAGMA user_version"), 7);
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM sessions WHERE parent_session IS NULL"
            ),
            2
        );
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM sessions WHERE spawn_event IS NOT NULL"
            ),
            1
        );
        assert_eq!(count(&conn, "SELECT count(*) FROM events"), 16);
        for table in ["sessions", "events", "blobs", "projects", "mcp_catalog"] {
            let n = count(&conn, &format!("SELECT count(*) FROM {table}"));
            assert!(n > 0, "table {table} is empty");
        }
    }
    remove_db(&path);
}
/// Root 1 mixes kinds: e_r1_03 (ts 1150) is out of order under
/// e_r1_02 (ts 1200); e_r1_04/e_r1_05 tie at ts 1300. Root 1 also
/// carries the agent_spawn/agent_report pair, the peer_report for
/// s_peer01, the sessionless bash_job and the orphan agent_report.
/// s_peer01 owns its peer_spawn and a later non-closing peer_turn.
const V7_ROWS: &str = r#"
INSERT INTO events VALUES('e_r1_01',NULL,'s_root01',1100,'user','p_legacy',0,0,0,CAST('{"text":"hi"}' AS BLOB));
INSERT INTO events VALUES('e_r1_02','e_r1_01','s_root01',1200,'assistant','p_legacy',0,0,0,CAST('{"content":[]}' AS BLOB));
INSERT INTO events VALUES('e_r1_03','e_r1_02','s_root01',1150,'tool_result','p_legacy',0,0,0,CAST('{"content":"ok","is_error":false,"name":"read","tool_use_id":"t1"}' AS BLOB));
INSERT INTO events VALUES('e_r1_04','e_r1_03','s_root01',1300,'context','p_legacy',0,0,0,CAST('{"source":"x","text":"ctx"}' AS BLOB));
INSERT INTO events VALUES('e_r1_05','e_r1_04','s_root01',1300,'steer','p_legacy',0,0,0,CAST('{"text":"go"}' AS BLOB));
INSERT INTO events VALUES('e_r1_06','e_r1_05','s_root01',1400,'agent_spawn','p_legacy',0,0,0,CAST('{"job_id":"s_child1","preset":"finder","description":"find"}' AS BLOB));
INSERT INTO events VALUES('e_r1_07','e_r1_06','s_root01',1700,'agent_report','p_legacy',0,0,0,CAST('{"job_id":"s_child1","status":"end_turn","preset":"finder","report":"found"}' AS BLOB));
INSERT INTO events VALUES('e_r1_08','e_r1_07','s_root01',1800,'compaction','p_legacy',0,0,0,CAST('{"summary":"s","mode":"auto"}' AS BLOB));
INSERT INTO events VALUES('e_r1_09','e_r1_08','s_root01',2200,'peer_report','p_legacy',0,0,0,CAST('{"job_id":"s_peer01","peer":"helper","status":"completed","report":"r"}' AS BLOB));
INSERT INTO events VALUES('e_r1_10','e_r1_09','s_root01',2300,'bash_job','p_legacy',0,0,0,CAST('{"job_id":"j_bash1","command":"echo hi\nsecond","exit_code":0,"outcome":"ok"}' AS BLOB));
INSERT INTO events VALUES('e_r1_11','e_r1_10','s_root01',2400,'agent_report','p_legacy',0,0,0,CAST('{"job_id":"s_missing","status":"end_turn","preset":"x","report":"orphan"}' AS BLOB));
INSERT INTO events VALUES('e_c1_01',NULL,'s_child1',1510,'user','p_legacy',0,0,0,CAST('{"text":"find"}' AS BLOB));
INSERT INTO events VALUES('e_c1_02','e_c1_01','s_child1',1600,'assistant','p_legacy',0,0,0,CAST('{"content":[]}' AS BLOB));
INSERT INTO events VALUES('e_p1_01',NULL,'s_peer01',1910,'peer_spawn','p_legacy',0,0,0,CAST('{"job_id":"s_peer01","peer":"helper","type":"oir","description":"d"}' AS BLOB));
INSERT INTO events VALUES('e_p1_02','e_p1_01','s_peer01',1950,'user','p_legacy',0,0,0,CAST('{"text":"task"}' AS BLOB));
INSERT INTO events VALUES('e_p1_03','e_p1_02','s_peer01',2250,'peer_turn','p_legacy',0,0,0,CAST('{"job_id":"s_peer01","peer":"helper","status":"completed","report":"again"}' AS BLOB));
UPDATE events SET tokens_in=10, tokens_out=5 WHERE id='e_r1_02';
UPDATE events SET tokens_in=7, tokens_out=3 WHERE id='e_c1_02';
INSERT INTO blobs(hash,size,data) VALUES('2cf24dba',5,CAST('hello' AS BLOB));
INSERT INTO projects(path,added_ns,removed) VALUES('/tmp/legacy',100,0);
INSERT INTO mcp_catalog(server,name,description,schema,fetched_ns,expires_ns,cache_scope,auth_hash) VALUES('srv','tool','d','{}',1,2,'c','h');
"#;
pub(super) fn insert_rows(conn: &Connection) {
    conn.execute_batch(V7_ROWS).unwrap();
}
