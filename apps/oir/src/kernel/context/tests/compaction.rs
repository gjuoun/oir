use super::*;

#[test]
fn context_compaction_request_cached_keeps_prefix() {
    let path = vec![
        ev_id(1, kind::USER, r#"{"text":"hi"}"#),
        ev_id(
            2,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"hello"}]}"#,
        ),
    ];
    let tools = std::sync::Arc::new(vec![llm::ToolDef::new(
        "codemode",
        "run code",
        serde_json::json!({"type": "object"}),
    )]);
    let req = compaction_request(
        &path,
        "group/flash",
        CompactMode::Cached,
        10,
        0,
        "LOOP-SYSTEM-<codemode>",
        tools.clone(),
    );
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
    let text = last["content"]
        .as_array()
        .and_then(|blocks| blocks.last())
        .and_then(|block| block["text"].as_str())
        .expect("instruction text");
    assert_eq!(text, COMPACTION_PROMPT);
}

#[test]
fn context_compaction_transcript_keeps_job_result() {
    let events = vec![
        ev(kind::USER, r#"{"text":"go"}"#, 0, 0),
        ev(
            kind::CONTEXT,
            r#"{"text":"<agent-result job-id=\"s_child\" outcome=\"ok\">\nBG REPORT\n</agent-result>","source":"harness"}"#,
            0,
            0,
        ),
    ];
    let t = transcript(&events, "EARLIER", 2000);
    assert!(t.contains("<agent-result"), "{t}");
    assert!(t.contains("BG REPORT"), "{t}");
}

#[test]
fn context_compaction_transcript_omits_oldest() {
    let z = "z".repeat(400);
    let events: Vec<Event> = (0..40)
        .map(|i| {
            ev(
                kind::USER,
                &format!(r#"{{"text":"message {i} {z}"}}"#),
                0,
                0,
            )
        })
        .collect();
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
}

#[test]
fn context_compaction_replay_merges_summary() {
    let payload = compaction_payload(
        "CHAPTER",
        Some(1),
        123,
        CompactMode::Cached,
        Usage::default(),
    );
    let path = vec![
        ev_id(1, kind::USER, r#"{"text":"older ask"}"#),
        ev_id(
            2,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"reading"},{"type":"tool_use","id":"t1","name":"read","input":{"path":"a.txt"}}]}"#,
        ),
        ev_id(
            3,
            kind::TOOL_RESULT,
            r#"{"tool_use_id":"t1","name":"read","content":"file body","is_error":false}"#,
        ),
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
        assert!(
            !(w[0]["role"] == "user" && w[1]["role"] == "user"),
            "consecutive user messages: {msgs}"
        );
    }
    let has_use = arr.iter().any(|m| {
        m["content"].as_array().is_some_and(|blocks| {
            blocks
                .iter()
                .any(|b| b["type"] == "tool_use" && b["id"] == "t1")
        })
    });
    let has_result = arr.iter().any(|m| {
        m["content"].as_array().is_some_and(|blocks| {
            blocks
                .iter()
                .any(|b| b["type"] == "tool_result" && b["tool_use_id"] == "t1")
        })
    });
    assert!(
        has_use && has_result,
        "kept tool_result stays paired: {msgs}"
    );
}

#[test]
fn context_compaction_summary_text_marks_cut() {
    let cut = llm::StreamResult {
        text: "summary body".to_owned(),
        stop_reason: Some("max_tokens".to_owned()),
        ..Default::default()
    };
    let text = summary_text(&cut).expect("summary");
    assert!(text.ends_with("[the summary was cut off here]"), "{text}");
    let blank = llm::StreamResult {
        text: "   \n".to_owned(),
        stop_reason: Some("end_turn".to_owned()),
        ..Default::default()
    };
    assert_eq!(summary_text(&blank), None);
}
