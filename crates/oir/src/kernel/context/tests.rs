use super::*;

mod images;

fn ev(kind: &str, payload: &str, tokens_in: i64, tokens_out: i64) -> Event {
    Event {
        id: String::new(),
        parent_id: String::new(),
        session_id: "s1".to_owned(),
        ts_ns: 0,
        kind: kind.to_owned(),
        plugin_id: String::new(),
        tokens_in,
        tokens_out,
        tainted: false,
        payload: payload.to_owned(),
    }
}

fn user(text: &str) -> Event {
    ev(kind::USER, &format!(r#"{{"text":"{text}"}}"#), 0, 0)
}

#[test]
fn context_estimate_grows_with_path() {
    let one = vec![user("hello")];
    let mut two = one.clone();
    two.push(ev(
        kind::TOOL_RESULT,
        r#"{"tool_use_id":"t1","content":"a much longer tool result body here","is_error":false}"#,
        0,
        0,
    ));
    let e1 = estimate_tokens(&one);
    let e2 = estimate_tokens(&two);
    assert!(e1 > 0, "non-empty estimate");
    assert!(e2 > e1, "estimate grows: {e1} -> {e2}");
    assert_eq!(estimate_tokens(&[]), 0);
}

#[test]
fn context_estimate_anchors_on_last_usage() {
    let events = vec![
        user("ignored preamble that is quite long long long long"),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"hi"}]}"#,
            100,
            23,
        ),
        user("next question"),
    ];
    let est = estimate_tokens(&events);
    assert!(est >= 123, "anchored on tokens_in+tokens_out: {est}");
    assert!(est < 200, "preamble not double-counted: {est}");
}

#[test]
fn context_threshold_predicate() {
    assert!(over_threshold(400_000, DEFAULT_COMPACT_THRESHOLD_TOKENS));
    assert!(over_threshold(400_001, DEFAULT_COMPACT_THRESHOLD_TOKENS));
    assert!(!over_threshold(399_999, DEFAULT_COMPACT_THRESHOLD_TOKENS));
    assert!(!over_threshold(10, 0), "zero threshold disables");
}

fn ev_id(id: &str, kind: &str, payload: &str) -> Event {
    let mut e = ev(kind, payload, 0, 0);
    e.id = id.to_owned();
    e
}

#[test]
fn context_visible_follows_keep_from() {
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id("a1", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id(
            "c1",
            kind::COMPACTION,
            r#"{"summary":"s","keep_from":"a1"}"#,
        ),
    ];
    assert_eq!(
        visible(&path),
        Visible {
            compaction: Some(2),
            start: 1
        }
    );

    let missing = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id(
            "c1",
            kind::COMPACTION,
            r#"{"summary":"s","keep_from":"nope"}"#,
        ),
        ev_id("u2", kind::USER, r#"{"text":"after"}"#),
    ];
    assert_eq!(
        visible(&missing),
        Visible {
            compaction: Some(1),
            start: 2
        }
    );
    assert_eq!(
        visible(&path[..2]),
        Visible {
            compaction: None,
            start: 0
        }
    );
}

#[test]
fn context_choose_cut_keeps_last_turn() {
    let big = "y".repeat(1600);
    let result = format!(r#"{{"tool_use_id":"t","content":"{big}"}}"#);
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id("a1", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id("r1", kind::TOOL_RESULT, &result),
        ev_id("a2", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id("r2", kind::TOOL_RESULT, &result),
    ];
    assert_eq!(choose_cut(&path, 0, 10), 3, "tight budget keeps last turn");
    assert_eq!(
        choose_cut(&path, 0, 818),
        1,
        "room for one more round lands on an assistant boundary, not a tool_result"
    );
    assert_eq!(
        choose_cut(&path, 3, 100_000),
        3,
        "never before the current context start"
    );
    assert_eq!(
        minimal_cut(&path[..1], 0),
        0,
        "user kept before any model turn"
    );
}

#[test]
fn context_keep_budget_caps() {
    assert_eq!(keep_budget(100, 1_000), 12);
    assert_eq!(keep_budget(1_000, 100), 25);
    assert_eq!(keep_budget(1_000_000, 1_000_000), KEEP_TOKENS);
    assert_eq!(keep_budget(0, 100), 0);
}

#[test]
fn context_limit_reduces_to_window() {
    assert_eq!(limit(DEFAULT_COMPACT_THRESHOLD_TOKENS, 0, 32_000), 400_000);
    assert_eq!(limit(400_000, 100_000, 32_000), 63_750);
    assert_eq!(limit(400_000, 10, 32_000), 6);
    assert_eq!(limit(400_000, 1, 32_000), 1);
}

#[test]
fn context_effective_threshold() {
    // No configured threshold and no window: compaction disabled.
    assert_eq!(effective_threshold(0, 0, 16_384), 0);
    // Default model: contextWindow 128000, maxTokens 16384 -> 94873.
    assert_eq!(effective_threshold(0, 128_000, 16_384), 94_873);
    // Tiny model: window 1000, maxTokens 200 -> reserve 250 -> 637.
    assert_eq!(effective_threshold(0, 1_000, 200), 637);
    // Explicit threshold is used as-is when no window is known.
    assert_eq!(effective_threshold(200, 0, 16_384), 200);
    // Explicit threshold is a cap: a smaller window lowers it.
    assert_eq!(effective_threshold(200, 1_000, 200), 200);
    assert_eq!(effective_threshold(900, 1_000, 200), 637);
}

#[test]
fn context_compaction_request_cached_keeps_prefix() {
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"hi"}"#),
        ev_id(
            "a1",
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"hello"}]}"#,
        ),
    ];
    let req = compaction_request(&path, "group/flash", CompactMode::Cached, 10, 0);
    assert!(!req.tools.is_empty(), "cached request keeps tools");
    let sys = agent::system_prompt();
    assert_eq!(req.system.as_deref(), Some(sys.as_str()));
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
    let payload = compaction_payload("CHAPTER", "u1", 123, CompactMode::Cached, Usage::default());
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"older ask"}"#),
        ev_id(
            "a1",
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"reading"},{"type":"tool_use","id":"t1","name":"read","input":{"path":"a.txt"}}]}"#,
        ),
        ev_id(
            "r1",
            kind::TOOL_RESULT,
            r#"{"tool_use_id":"t1","name":"read","content":"file body","is_error":false}"#,
        ),
        ev_id("c1", kind::COMPACTION, &payload),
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
