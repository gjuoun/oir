mod suite {
    //! Event/blob/project/mcp rows of the shared v7 fixture (OIR-198).

    use rusqlite::{Connection, params};

    /// (id, parent_id, session_id, ts_ns, kind, payload).
    type EventRow = (
        &'static str,
        Option<&'static str>,
        &'static str,
        i64,
        &'static str,
        &'static str,
    );

    fn insert_event(conn: &Connection, e: &EventRow) {
        conn.execute(
            "INSERT INTO events(id, parent_id, session_id, ts_ns, kind, plugin_id, \
             tokens_in, tokens_out, tainted, payload) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'p_legacy', 0, 0, 0, ?6)",
            params![e.0, e.1, e.2, e.3, e.4, e.5.as_bytes()],
        )
        .unwrap();
    }

    /// Root 1 mixes kinds: e_r1_03 (ts 1150) is out of order under
    /// e_r1_02 (ts 1200); e_r1_04/e_r1_05 tie at ts 1300. Root 1 also
    /// carries the agent_spawn/agent_report pair, the peer_report for
    /// s_peer01, the sessionless bash_job and the orphan agent_report.
    /// s_peer01 owns its peer_spawn and a later non-closing peer_turn.
    pub(crate) fn insert_rows(conn: &Connection) {
        let events: [EventRow; 16] = [
            (
                "e_r1_01",
                None,
                "s_root01",
                1_100,
                "user",
                r#"{"text":"hi"}"#,
            ),
            (
                "e_r1_02",
                Some("e_r1_01"),
                "s_root01",
                1_200,
                "assistant",
                r#"{"content":[]}"#,
            ),
            (
                "e_r1_03",
                Some("e_r1_02"),
                "s_root01",
                1_150,
                "tool_result",
                r#"{"content":"ok","is_error":false,"name":"read","tool_use_id":"t1"}"#,
            ),
            (
                "e_r1_04",
                Some("e_r1_03"),
                "s_root01",
                1_300,
                "context",
                r#"{"source":"x","text":"ctx"}"#,
            ),
            (
                "e_r1_05",
                Some("e_r1_04"),
                "s_root01",
                1_300,
                "steer",
                r#"{"text":"go"}"#,
            ),
            (
                "e_r1_06",
                Some("e_r1_05"),
                "s_root01",
                1_400,
                "agent_spawn",
                r#"{"job_id":"s_child1","preset":"finder","description":"find"}"#,
            ),
            (
                "e_r1_07",
                Some("e_r1_06"),
                "s_root01",
                1_700,
                "agent_report",
                r#"{"job_id":"s_child1","status":"end_turn","preset":"finder","report":"found"}"#,
            ),
            (
                "e_r1_08",
                Some("e_r1_07"),
                "s_root01",
                1_800,
                "compaction",
                r#"{"summary":"s","mode":"auto"}"#,
            ),
            (
                "e_r1_09",
                Some("e_r1_08"),
                "s_root01",
                2_200,
                "peer_report",
                r#"{"job_id":"s_peer01","peer":"helper","status":"completed","report":"r"}"#,
            ),
            (
                "e_r1_10",
                Some("e_r1_09"),
                "s_root01",
                2_300,
                "bash_job",
                r#"{"job_id":"j_bash1","command":"echo hi\nsecond","exit_code":0,"outcome":"ok"}"#,
            ),
            (
                "e_r1_11",
                Some("e_r1_10"),
                "s_root01",
                2_400,
                "agent_report",
                r#"{"job_id":"s_missing","status":"end_turn","preset":"x","report":"orphan"}"#,
            ),
            (
                "e_c1_01",
                None,
                "s_child1",
                1_510,
                "user",
                r#"{"text":"find"}"#,
            ),
            (
                "e_c1_02",
                Some("e_c1_01"),
                "s_child1",
                1_600,
                "assistant",
                r#"{"content":[]}"#,
            ),
            (
                "e_p1_01",
                None,
                "s_peer01",
                1_910,
                "peer_spawn",
                r#"{"job_id":"s_peer01","peer":"helper","type":"oir","description":"d"}"#,
            ),
            (
                "e_p1_02",
                Some("e_p1_01"),
                "s_peer01",
                1_950,
                "user",
                r#"{"text":"task"}"#,
            ),
            (
                "e_p1_03",
                Some("e_p1_02"),
                "s_peer01",
                2_250,
                "peer_turn",
                r#"{"job_id":"s_peer01","peer":"helper","status":"completed","report":"again"}"#,
            ),
        ];
        for e in &events {
            insert_event(conn, e);
        }
        conn.execute(
            "UPDATE events SET tokens_in = 10, tokens_out = 5 WHERE id = 'e_r1_02'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE events SET tokens_in = 7, tokens_out = 3 WHERE id = 'e_c1_02'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO blobs(hash, size, data) VALUES ('2cf24dba', 5, ?1)",
            params![b"hello".as_slice()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO projects(path, added_ns, removed) VALUES ('/tmp/legacy', 100, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mcp_catalog(server, name, description, schema, fetched_ns, \
             expires_ns, cache_scope, auth_hash) \
             VALUES ('srv', 'tool', 'd', '{}', 1, 2, 'c', 'h')",
            [],
        )
        .unwrap();
    }
}

pub(super) use suite::insert_rows;
