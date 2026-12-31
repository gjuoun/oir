mod suite {
    use crate::kernel::store::{AppendOptions, Store};

    use super::super::migrate_fixture::build_v7_fixture;
    use super::super::{remove_db, temp_db, user_version};

    #[test]
    fn store_migrates_v7_to_v2() {
        let path = temp_db("migrate_v7");
        build_v7_fixture(&path);
        {
            let mut store = Store::open(&path).unwrap();
            assert_eq!(user_version(&store), 2);
            // Root session aggregates, head and root_session.
            let r1 = store.get_session("s_root01").unwrap().unwrap();
            assert_eq!(r1.n_events, 11);
            assert_eq!(r1.head, Some(16));
            assert_eq!(r1.head_seq, 11);
            assert_eq!(r1.updated_ns, 2_400);
            assert_eq!(r1.tokens_in_total, 10);
            assert_eq!(r1.tokens_out_total, 5);
            assert_eq!(r1.cost_micro_total, 0);
            assert_eq!(r1.root_session, "s_root01");
            assert_eq!(r1.profile, "default");
            assert_eq!(r1.parent_session, "");
            // Empty session: updated_ns == created_ns, no head.
            let r2 = store.get_session("s_root02").unwrap().unwrap();
            assert_eq!(r2.n_events, 0);
            assert_eq!(r2.updated_ns, 5_000);
            assert_eq!(r2.head, None);
            assert_eq!(r2.head_seq, 0);
            assert_eq!(r2.title, "");
            // Agent child: parent chain, spawn_event, identity columns.
            let c1 = store.get_session("s_child1").unwrap().unwrap();
            assert_eq!(c1.parent_session, "s_root01");
            assert_eq!(c1.root_session, "s_root01");
            assert_eq!(c1.spawn_event, Some(6));
            assert_eq!(c1.agent, "finder");
            assert_eq!(c1.name, "lookup");
            assert_eq!(c1.model, "m1");
            assert_eq!(c1.effort, "low");
            assert_eq!(c1.head, Some(8));
            assert_eq!(c1.head_seq, 2);
            assert_eq!(c1.n_events, 2);
            assert_eq!(c1.tokens_in_total, 7);
            assert_eq!(c1.tokens_out_total, 3);
            // Peer child: spawn_event inferred from its peer_spawn job_id.
            let p1 = store.get_session("s_peer01").unwrap().unwrap();
            assert_eq!(p1.parent_session, "s_root01");
            assert_eq!(p1.root_session, "s_root01");
            assert_eq!(p1.spawn_event, Some(11));
            assert_eq!(p1.n_events, 3);
            assert_eq!(p1.head, Some(14));
            assert_eq!(p1.head_seq, 3);
            assert_eq!(p1.updated_ns, 2_250);
            // Per-session seq 1..n and global id order by (ts_ns, old_id).
            let events = store.events_after_seq("s_root01", 0, 100).unwrap();
            assert_eq!(events.len(), 11);
            let seqs: Vec<i64> = events.iter().map(|e| e.seq).collect();
            assert_eq!(seqs, (1..=11).collect::<Vec<_>>());
            let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
            assert_eq!(
                kinds,
                [
                    "user",
                    "tool_result",
                    "assistant",
                    "context",
                    "steer",
                    "agent_spawn",
                    "agent_report",
                    "compaction",
                    "peer_report",
                    "bash_job",
                    "agent_report",
                ]
            );
            let ids: Vec<i64> = events.iter().map(|e| e.id).collect();
            assert_eq!(ids, [1, 2, 3, 4, 5, 6, 9, 10, 13, 15, 16]);
            // The out-of-order tool_result (seq 2) hangs under the
            // later-ts assistant (seq 3): depth 2.
            assert_eq!(events[0].parent_id, None);
            assert_eq!(events[0].depth, 0);
            assert_eq!(events[1].parent_id, Some(3));
            assert_eq!(events[1].depth, 2);
            assert_eq!(events[2].depth, 1);
            assert_eq!(store.head_path("s_root01").unwrap().len(), 11);
            // Durable high-water mark: next event id is max + 1.
            let next: i64 = rusqlite::Connection::open(&path)
                .unwrap()
                .query_row(
                    "SELECT next_value FROM counters WHERE name = 'event_id'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            // (the flusher may have renewed the block past max + 1 already)
            assert!(next >= 17, "durable event_id high-water mark {next}");
            // v7 plugin_id is dropped; v2 job columns present.
            let ev_cols: Vec<String> = {
                let conn = store.lock_conn();
                let mut stmt = conn
                    .prepare("SELECT name FROM pragma_table_info('events')")
                    .unwrap();
                let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
                rows.map(|r| r.unwrap()).collect()
            };
            assert!(!ev_cols.iter().any(|c| c == "plugin_id"), "{ev_cols:?}");
            assert!(ev_cols.iter().any(|c| c == "job_status"));
            assert!(ev_cols.iter().any(|c| c == "job_ref"));
            // blobs / projects / mcp_catalog copied verbatim.
            assert_eq!(store.get_blob("2cf24dba").unwrap(), Some(b"hello".to_vec()));
            let (projects, mcp): (i64, i64) = {
                let conn = store.lock_conn();
                (
                    conn.query_row("SELECT count(*) FROM projects", [], |r| r.get(0))
                        .unwrap(),
                    conn.query_row("SELECT count(*) FROM mcp_catalog", [], |r| r.get(0))
                        .unwrap(),
                )
            };
            assert_eq!((projects, mcp), (1, 1));
            // New appends lease past the migrated high-water marks.
            let ev = store
                .append("s_root01", "user", "{}", AppendOptions::default())
                .unwrap();
            assert_eq!(ev.id, 17);
            assert_eq!(ev.seq, 12);
            let c_ev = store
                .append("s_child1", "user", "{}", AppendOptions::default())
                .unwrap();
            assert_eq!(c_ev.seq, 3);
            store.flush().unwrap();
        }
        // Reopening the migrated file works as a normal v2 store.
        let store = Store::open(&path).unwrap();
        assert_eq!(user_version(&store), 2);
        let summary = store.session_summary("s_child1").unwrap().unwrap();
        assert_eq!(summary.id, "s_child1");
        assert_eq!(
            store
                .history_events("s_root01", 0, 100)
                .unwrap()
                .events
                .len(),
            12
        );
        drop(store);
        remove_db(&path);
    }

    #[test]
    fn store_migrates_v7_with_config_profile() {
        let path = temp_db("migrate_relay");
        build_v7_fixture(&path);
        let store = Store::open_with_profile(&path, "relay").unwrap();
        for sid in ["s_root01", "s_root02", "s_child1", "s_peer01"] {
            let s = store.get_session(sid).unwrap().unwrap();
            assert_eq!(s.profile, "relay", "session {sid}");
        }
        drop(store);
        remove_db(&path);
        let path = temp_db("migrate_default");
        build_v7_fixture(&path);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.get_session("s_child1").unwrap().unwrap().profile,
            "default"
        );
        drop(store);
        remove_db(&path);
    }

    #[test]
    fn store_migration_failure_leaves_legacy_file_untouched() {
        let path = temp_db("migrate_bad");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, \
                 head TEXT, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', \
                 parent_session TEXT, spawn_event TEXT, agent TEXT, name TEXT, model TEXT, \
                 effort TEXT); \
                 PRAGMA user_version = 7;",
            )
            .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let dir = std::env::temp_dir();
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let leftovers = || -> Vec<String> {
            std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(std::result::Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.contains(&name) && n.contains(".migrate-"))
                .collect()
        };
        let err = Store::open(&path).unwrap_err().to_string();
        assert!(
            err.contains("legacy store migration v7 -> v2 failed"),
            "{err}"
        );
        assert!(
            err.contains("no such table: events"),
            "cause names the missing table: {err}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(
            leftovers().is_empty(),
            "leftover temp files: {:?}",
            leftovers()
        );
        assert!(!std::path::Path::new(&format!("{}-wal", path.display())).exists());
        remove_db(&path);
        // A dangling legacy head fails closed the same way.
        let path = temp_db("migrate_dangling");
        build_v7_fixture(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "UPDATE sessions SET head = 'e_missing' WHERE id = 's_root02'",
                [],
            )
            .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let err = Store::open(&path).unwrap_err().to_string();
        assert!(err.contains("dangling head e_missing"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        remove_db(&path);
    }
}
