use super::*;
fn has_block(arr: &[serde_json::Value], ty: &str, key: &str, id: &str) -> bool {
    arr.iter().any(|m| {
        m["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|b| b["type"] == ty && b[key] == id))
    })
}
fn stream_result(text: &str, stop_reason: &str) -> llm::StreamResult {
    llm::StreamResult {
        text: text.to_owned(),
        stop_reason: Some(stop_reason.to_owned()),
        ..Default::default()
    }
}
#[test]
fn context_compaction_cases() {
    let hello = r#"{"content":[{"type":"text","text":"hello"}]}"#;
    let path = vec![user_id(1, "hi"), ev_id(2, kind::ASSISTANT, hello)];
    let tools = std::sync::Arc::new(vec![llm::ToolDef::new(
        "codemode",
        "run code",
        serde_json::json!({"type": "object"}),
    )]);
    let __a0 = CompactMode::Cached;
    let __a1 = "LOOP-SYSTEM-<codemode>";
    let req = compaction_request(&path, "group/flash", __a0, 10, 0, __a1, tools.clone());
    assert!(!req.tools.is_empty(), "cached request keeps tools");
    assert_eq!(*req.tools, *tools, "cached request uses passed tools");
    assert_eq!(req.system.as_deref(), Some("LOOP-SYSTEM-<codemode>"));
    assert_eq!(req.max_tokens, SUMMARY_MAX_TOKENS);
    let base = agent::build_messages(&path);
    let base_arr = base.as_array().expect("base messages");
    let req_arr = req.messages.as_array().expect("request messages");
    assert_eq!(req_arr.len(), base_arr.len() + 1, "{}", req.messages);
    assert_eq!(&req_arr[..base_arr.len()], base_arr.as_slice());
    let last = req_arr.last().expect("trailing instruction");
    assert_eq!(last["role"], "user");
    let __g0 = last["content"].as_array().and_then(|blocks| blocks.last());
    let __c1 = __g0.and_then(|block| block["text"].as_str());
    let text = __c1.expect("instruction text");
    assert_eq!(text, COMPACTION_PROMPT);
    let payload = r#"{"text":"<agent-result job-id=\"s_child\" outcome=\"ok\">\nBG REPORT\n</agent-result>","source":"harness"}"#;
    let events = vec![user("go"), ev(kind::CONTEXT, payload, 0, 0)];
    let t = transcript(&events, "EARLIER", 2000);
    assert!(t.contains("<agent-result"), "{t}");
    assert!(t.contains("BG REPORT"), "{t}");
    let z = "z".repeat(400);
    let events: Vec<Event> = (0..40).map(|i| user(&format!("message {i} {z}"))).collect();
    let t = transcript(&events, "EARLIER", 2000);
    assert!(t.starts_with("<earlier-summary>\nEARLIER"), "{t}");
    assert!(t.contains("earlier entries omitted"), "{t}");
    assert!(t.contains("message 39"), "newest entry present");
    assert!(!t.contains("message 0 "), "oldest entry dropped");
    assert!(
        tokens_of_bytes(t.len()) <= 2100,
        "transcript tokens {} exceed budget slack",
        tokens_of_bytes(t.len())
    );
    let __a0 = "CHAPTER";
    let payload = compaction_payload(__a0, Some(1), 123, CompactMode::Cached, Usage::default());
    let blocks = r#"{"content":[{"type":"text","text":"reading"},{"type":"tool_use","id":"t1","name":"read","input":{"path":"a.txt"}}]}"#;
    let result = r#"{"tool_use_id":"t1","name":"read","content":"file body","is_error":false}"#;
    let path = vec![
        user_id(1, "older ask"),
        ev_id(2, kind::ASSISTANT, blocks),
        ev_id(3, kind::TOOL_RESULT, result),
        ev_id(4, kind::COMPACTION, &payload),
    ];
    let msgs = replay_messages(&path, &payload);
    let arr = msgs.as_array().expect("messages array");
    assert_eq!(arr[0]["role"], "user");
    let first = arr[0]["content"].as_array().expect("first content");
    let summary = first[0]["text"].as_str().expect("summary block");
    assert!(summary.contains("<conversation-summary>"), "{summary}");
    assert!(summary.contains("CHAPTER"), "{summary}");
    assert_eq!(first[1]["text"], "older ask", "original user block kept");
    for w in arr.windows(2) {
        let __a = !(w[0]["role"] == "user" && w[1]["role"] == "user");
        assert!(__a, "consecutive user messages: {msgs}");
    }
    let has_use = has_block(arr, "tool_use", "id", "t1");
    let has_result = has_block(arr, "tool_result", "tool_use_id", "t1");
    let __a = has_use && has_result;
    assert!(__a, "kept tool_result stays paired: {msgs}");
    let text = summary_text(&stream_result("summary body", "max_tokens")).expect("summary");
    assert!(text.ends_with("[the summary was cut off here]"), "{text}");
    assert_eq!(summary_text(&stream_result("   \n", "end_turn")), None);
}
