use super::*;

fn ev(kind: &str, payload: &str) -> Event {
    Event {
        id: String::new(),
        parent_id: String::new(),
        session_id: "s1".to_owned(),
        ts_ns: 0,
        kind: kind.to_owned(),
        plugin_id: String::new(),
        tokens_in: 0,
        tokens_out: 0,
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
            r#"{"agent_id":"s_child","agent":"general","description":"d","status":"stop","report":"BG REPORT","footer":"","usage":{}}"#,
        ),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"final"}],"stop_reason":"end_turn"}"#,
        ),
    ];
    let msgs = build_messages(&events);
    let text = msgs.to_string();
    assert!(text.contains("BG REPORT"), "{msgs}");
    assert!(text.contains("[agent general"), "{msgs}");
    assert!(text.contains("id s_child"), "{msgs}");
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
