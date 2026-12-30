use super::*;

pub(super) fn ev(kind: &str, payload: &str) -> Event {
    Event {
        id: 0,
        parent_id: None,
        seq: 0,
        depth: 0,
        session_id: "s1".to_owned(),
        ts_ns: 0,
        kind: kind.to_owned(),
        tokens_in: 0,
        tokens_out: 0,
        job_status: None,
        job_ref: None,
        cost_micro: 0,
        tainted: false,
        payload: payload.to_owned(),
    }
}

#[test]
fn agent_messages_rebuild_turn_path() {
    let events = vec![
        ev(kind::USER, r#"{"text":"read a.txt"}"#),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"checking"},{"type":"tool_use","id":"t1","name":"read","input":{"path":"a.txt"}}]}"#,
        ),
        ev(
            kind::TOOL_RESULT,
            r#"{"tool_use_id":"t1","name":"read","content":"hello file","is_error":false}"#,
        ),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"done"}],"stop_reason":"end_turn"}"#,
        ),
    ];
    let msgs = build_messages(&events);
    let arr = msgs.as_array().expect("messages array");
    assert_eq!(arr.len(), 4, "{msgs}");
    assert_eq!(arr[0]["role"], "user");
    assert_eq!(arr[0]["content"][0]["text"], "read a.txt");
    assert_eq!(arr[1]["role"], "assistant");
    assert_eq!(arr[1]["content"][1]["type"], "tool_use");
    assert_eq!(arr[1]["content"][1]["input"]["path"], "a.txt");
    assert_eq!(arr[2]["role"], "user");
    assert_eq!(arr[2]["content"][0]["type"], "tool_result");
    assert_eq!(arr[2]["content"][0]["tool_use_id"], "t1");
    assert_eq!(arr[2]["content"][0]["content"], "hello file");
    assert_eq!(arr[3]["role"], "assistant");
    assert_eq!(arr[3]["content"][0]["text"], "done");
}

#[test]
fn agent_messages_render_agent_report() {
    let events = vec![
        ev(kind::USER, r#"{"text":"go"}"#),
        ev(
            "agent_report",
            r#"{"job_id":"s_child","preset":"worker","description":"d","status":"stop","report":"BG REPORT","footer":"","usage":{}}"#,
        ),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"final"}],"stop_reason":"end_turn"}"#,
        ),
    ];
    let msgs = build_messages(&events);
    let text = msgs.to_string();
    assert!(text.contains("BG REPORT"), "{msgs}");
    assert!(text.contains("[subagent job worker"), "{msgs}");
    assert!(text.contains("job_id s_child"), "{msgs}");
    let arr = msgs.as_array().unwrap();
    // Consecutive user blocks merge: report text is the second block.
    assert_eq!(arr[0]["role"], "user");
    assert_eq!(arr[0]["content"][1]["type"], "text");
    assert!(
        arr[0]["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("BG REPORT")
    );
}

#[test]
fn agent_messages_render_context_result() {
    let events = vec![
        ev(kind::USER, r#"{"text":"go"}"#),
        ev(
            kind::CONTEXT,
            r#"{"text":"<agent-result job-id=\"s_child\" outcome=\"ok\">\nBG REPORT\n</agent-result>","source":"harness","job_id":"s_child","outcome":"ok"}"#,
        ),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"final"}],"stop_reason":"end_turn"}"#,
        ),
    ];
    let msgs = build_messages(&events);
    let arr = msgs.as_array().unwrap();
    let text = arr[0]["content"][1]["text"].as_str().expect("result text");
    assert!(
        text.contains(r#"<agent-result job-id="s_child" outcome="ok">"#),
        "{text}"
    );
    assert!(text.contains("BG REPORT"), "{text}");
    assert!(text.ends_with("</agent-result>"), "{text}");
}

#[test]
fn subagent_report_render_includes_path() {
    let header = "[subagent job worker \u{00b7} stop \u{00b7} job_id s_child]";
    let with_path = vec![ev(
        "agent_report",
        r#"{"job_id":"s_child","preset":"worker","description":"d","status":"stop","report":"BODY","footer":"","path":"/tmp/oir/agent-0123abcd-report.md","usage":{}}"#,
    )];
    let msgs = build_messages(&with_path);
    let text = msgs[0]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.starts_with(&format!(
            "{header}\nreport: /tmp/oir/agent-0123abcd-report.md\nBODY"
        )),
        "{text}"
    );
    let without_path = vec![ev(
        "agent_report",
        r#"{"job_id":"s_child","preset":"worker","description":"d","status":"stop","report":"BODY","footer":"","path":"","usage":{}}"#,
    )];
    let msgs = build_messages(&without_path);
    let text = msgs[0]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.starts_with(&format!("{header}\nBODY")), "{text}");
    assert!(!text.contains("report:"), "{text}");
}

#[test]
fn agent_messages_flush_pending_tool_use() {
    let events = vec![
        ev(kind::USER, r#"{"text":"go"}"#),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"tool_use","id":"t9","name":"read","input":{}}]}"#,
        ),
    ];
    let msgs = build_messages(&events);
    let arr = msgs.as_array().expect("messages array");
    assert_eq!(arr.len(), 3, "{msgs}");
    assert_eq!(arr[2]["role"], "user");
    assert_eq!(arr[2]["content"][0]["type"], "tool_result");
    assert_eq!(arr[2]["content"][0]["tool_use_id"], "t9");
    assert_eq!(arr[2]["content"][0]["is_error"], true);
    assert!(
        arr[2]["content"][0]["content"]
            .as_str()
            .is_some_and(|c| c.contains("no result was recorded")),
        "{msgs}"
    );
}

#[test]
fn agent_messages_replay_keeps_images() {
    // Persist a tool_result with images, reload the session, rebuild the
    // messages: the images must still be on the tool_result block.
    use crate::kernel::store::{AppendOptions, SessionOptions, Store};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let db = std::env::temp_dir().join(format!(
        "oir-agent-images-{}-{nanos}.db",
        std::process::id()
    ));
    let sid;
    {
        let mut store = Store::open(&db).unwrap();
        sid = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        store
            .append(
                &sid,
                kind::USER,
                r#"{"text":"read pic.png"}"#,
                AppendOptions::default(),
            )
            .unwrap();
        store
            .append(
                &sid,
                kind::ASSISTANT,
                r#"{"content":[{"type":"tool_use","id":"t1","name":"read","input":{"path":"pic.png"}}]}"#,
                AppendOptions::default(),
            )
            .unwrap();
        store
            .append(
                &sid,
                kind::TOOL_RESULT,
                r#"{"tool_use_id":"t1","name":"read","content":"[image/png image pic.png, 24 bytes, 2x1]","is_error":false,"images":[{"media_type":"image/png","data":"iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]}"#,
                AppendOptions::default(),
            )
            .unwrap();
    }
    let store = Store::open(&db).unwrap();
    let events = store.head_path(&sid).unwrap();
    assert_eq!(events.len(), 3, "reloaded path");
    let msgs = build_messages(&events);
    let arr = msgs.as_array().expect("messages array");
    assert_eq!(arr.len(), 3, "{msgs}");
    let blk = &arr[2]["content"][0];
    assert_eq!(blk["type"], "tool_result");
    assert_eq!(blk["tool_use_id"], "t1");
    assert_eq!(blk["images"][0]["media_type"], "image/png");
    assert_eq!(blk["images"][0]["data"], "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB");
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_file(format!("{}-wal", db.display()));
    let _ = std::fs::remove_file(format!("{}-shm", db.display()));
}

#[test]
fn assistant_payload_carries_timing_fields() {
    let result = StreamResult {
        text: "hi".to_owned(),
        ttft_ms: Some(420),
        decode_ms: Some(1337),
        ..StreamResult::default()
    };
    let v: Value = serde_json::from_str(&assistant_payload(&result)).expect("json");
    assert_eq!(v["ttft_ms"], 420);
    assert_eq!(v["decode_ms"], 1337);
    let plain = assistant_payload(&StreamResult::default());
    let pv: Value = serde_json::from_str(&plain).expect("json");
    assert!(pv.get("ttft_ms").is_none());
    assert!(pv.get("decode_ms").is_none());
}

#[test]
fn agent_tool_defs_match_specs() {
    let defs = tool_defs();
    let specs = crate::tools::specs();
    assert_eq!(defs.len(), specs.len());
    for (d, s) in defs.iter().zip(specs.iter()) {
        assert_eq!(d.name, s.name);
        assert_eq!(d.description, s.description);
        assert_eq!(d.input_schema, s.schema);
    }
    assert_eq!(defs[0].name, "read");
}
