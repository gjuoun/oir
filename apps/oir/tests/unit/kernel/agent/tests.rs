use super::*;
pub(super) use crate::kernel::mcp::tests::fixtures::event as ev;
pub(super) fn u(text: &str) -> Event {
    ev(kind::USER, &json!({"text": text}).to_string())
}
pub(super) fn a(blocks: &Value) -> Event {
    ev(kind::ASSISTANT, &json!({"content": blocks}).to_string())
}
pub(super) fn a_stop(blocks: &Value, stop_reason: &str) -> Event {
    ev(
        kind::ASSISTANT,
        &json!({"content": blocks, "stop_reason": stop_reason}).to_string(),
    )
}
pub(super) fn tr(id: &str, name: &str, content: &str, is_error: bool) -> Event {
    let payload =
        json!({"tool_use_id": id, "name": name, "content": content, "is_error": is_error});
    ev(kind::TOOL_RESULT, &payload.to_string())
}
pub(super) fn report_ev(report: &str, path: &str) -> Event {
    let payload = json!({"job_id": "s_child", "preset": "worker", "description": "d", "status": "stop", "report": report, "footer": "", "path": path, "usage": {}});
    ev("agent_report", &payload.to_string())
}
#[test]
fn agent_messages_cases() {
    use crate::kernel::mcp::tests::fixtures::TempDir;
    use crate::kernel::store::{AppendOptions, SessionOptions, Store};
    let checking = json!([{"type": "text", "text": "checking"}, {"type": "tool_use", "id": "t1", "name": "read", "input": {"path": "a.txt"}}]);
    let done = json!([{"type": "text", "text": "done"}]);
    let events = vec![
        u("read a.txt"),
        a(&checking),
        tr("t1", "read", "hello file", false),
        a_stop(&done, "end_turn"),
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
    let fin = json!([{"type": "text", "text": "final"}]);
    let events = vec![
        u("go"),
        report_ev("BG REPORT", ""),
        a_stop(&fin, "end_turn"),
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
    let fin = json!([{"type": "text", "text": "final"}]);
    let result = json!({"text": "<agent-result job-id=\"s_child\" outcome=\"ok\">\nBG REPORT\n</agent-result>", "source": "harness", "job_id": "s_child", "outcome": "ok"});
    let events = vec![
        u("go"),
        ev(kind::CONTEXT, &result.to_string()),
        a_stop(&fin, "end_turn"),
    ];
    let msgs = build_messages(&events);
    let arr = msgs.as_array().unwrap();
    let text = arr[0]["content"][1]["text"].as_str().expect("result text");
    let __a = text.contains(r#"<agent-result job-id="s_child" outcome="ok">"#);
    assert!(__a, "{text}");
    assert!(text.contains("BG REPORT"), "{text}");
    assert!(text.ends_with("</agent-result>"), "{text}");
    let header = "[subagent job worker \u{00b7} stop \u{00b7} job_id s_child]";
    let with_path = vec![report_ev("BODY", "/tmp/oir/agent-0123abcd-report.md")];
    let msgs = build_messages(&with_path);
    let text = msgs[0]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.starts_with(&format!(
            "{header}\nreport: /tmp/oir/agent-0123abcd-report.md\nBODY"
        )),
        "{text}"
    );
    let without_path = vec![report_ev("BODY", "")];
    let msgs = build_messages(&without_path);
    let text = msgs[0]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.starts_with(&format!("{header}\nBODY")), "{text}");
    assert!(!text.contains("report:"), "{text}");
    let pending = json!([{"type": "tool_use", "id": "t9", "name": "read", "input": {}}]);
    let events = vec![u("go"), a(&pending)];
    let msgs = build_messages(&events);
    let arr = msgs.as_array().expect("messages array");
    assert_eq!(arr.len(), 3, "{msgs}");
    assert_eq!(arr[2]["role"], "user");
    assert_eq!(arr[2]["content"][0]["type"], "tool_result");
    assert_eq!(arr[2]["content"][0]["tool_use_id"], "t9");
    assert_eq!(arr[2]["content"][0]["is_error"], true);
    let content = arr[2]["content"][0]["content"].as_str();
    let __a = content.is_some_and(|c| c.contains("no result was recorded"));
    assert!(__a, "{msgs}");
    // Persist a tool_result with images, reload the session, rebuild the
    // messages: the images must still be on the tool_result block.
    let dir = TempDir::new("agent-images");
    let db = dir.join("a.db");
    let sid;
    {
        let mut store = Store::open(&db).unwrap();
        let __c1 = store.create_session("/tmp/a", SessionOptions::default());
        sid = __c1.unwrap();
        let tool_use =
            json!([{"type": "tool_use", "id": "t1", "name": "read", "input": {"path": "pic.png"}}]);
        let image_result = json!({"tool_use_id": "t1", "name": "read", "content": "[image/png image pic.png, 24 bytes, 2x1]", "is_error": false, "images": [{"media_type": "image/png", "data": "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]});
        let appended = [
            (kind::USER, json!({"text": "read pic.png"}).to_string()),
            (kind::ASSISTANT, json!({"content": tool_use}).to_string()),
            (kind::TOOL_RESULT, image_result.to_string()),
        ];
        for (ev_kind, payload) in appended {
            store
                .append(&sid, ev_kind, &payload, AppendOptions::default())
                .unwrap();
        }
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
    let result = StreamResult {
        text: "hi".to_owned(),
        ttft_ms: Some(420),
        decode_ms: Some(1337),
        ..StreamResult::default()
    };
    let v: Value = serde_json::from_str(&assistant_payload(&result)).expect("json");
    assert_eq!(v["ttft_ms"], 420);
    assert_eq!(v["decode_ms"], 1337);
    let pv: Value =
        serde_json::from_str(&assistant_payload(&StreamResult::default())).expect("json");
    assert!(pv.get("ttft_ms").is_none());
    assert!(pv.get("decode_ms").is_none());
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
