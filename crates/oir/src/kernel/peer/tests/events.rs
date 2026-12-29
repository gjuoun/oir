//! Peer ACP updates -> peer_message/peer_tool event mapping (OIR-182 Step 1).

use serde_json::{Value, json};

use super::super::session_report::peer_event_records;

fn frame(update: &Value) -> Value {
    json!({ "params": { "update": update } })
}

fn msg(text: &str) -> Value {
    frame(&json!({
        "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": text }
    }))
}

fn thought(text: &str) -> Value {
    frame(&json!({
        "sessionUpdate": "agent_thought_chunk",
        "content": { "type": "text", "text": text }
    }))
}

fn payloads(records: &[(&'static str, String)]) -> Vec<(String, Value)> {
    records
        .iter()
        .map(|(k, p)| {
            (
                (*k).to_owned(),
                serde_json::from_str(p).expect("payload json"),
            )
        })
        .collect()
}

#[test]
fn peer_events_mapping_concatenates_chunks_and_splits_thought() {
    let updates = vec![msg("Hel"), thought("think-"), msg("lo"), thought("ing")];
    let got = payloads(&peer_event_records(&updates));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_message");
    assert_eq!(got[0].1["text"], "Hello");
    assert_eq!(got[0].1["thought"], "think-ing");
}

#[test]
fn peer_events_mapping_pure_thought_lands_without_text() {
    let updates = vec![thought("solo")];
    let got = payloads(&peer_event_records(&updates));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_message");
    assert_eq!(got[0].1["text"], "");
    assert_eq!(got[0].1["thought"], "solo");
}

#[test]
fn peer_events_mapping_thought_then_message_flush_at_tool() {
    let updates = vec![
        thought("only-thought"),
        msg("before"),
        frame(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "tc-9", "title": "run", "rawInput": {"a": 1}
        })),
        msg("after"),
    ];
    let got = payloads(&peer_event_records(&updates));
    let kinds: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        vec!["peer_message", "peer_message", "peer_tool"],
        "{got:?}"
    );
    assert_eq!(got[0].1["text"], "before");
    assert_eq!(got[0].1["thought"], "only-thought");
    assert_eq!(got[1].1["text"], "after");
    assert!(got[1].1.get("thought").is_none(), "{got:?}");
    assert_eq!(got[2].1["title"], "run");
    assert_eq!(got[2].1["raw_input"]["a"], 1);
}

#[test]
fn peer_events_mapping_folds_tool_by_id_to_terminal() {
    let updates = vec![
        msg("FAKE-REPORT:"),
        frame(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "tc-1", "title": "call_mcp_tool",
            "rawInput": {"ServerName": "oir"}
        })),
        frame(
            &json!({"sessionUpdate": "tool_call_update", "toolCallId": "tc-1", "status": "in_progress"}),
        ),
        frame(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "tc-1", "status": "completed",
            "rawInput": {"ignored": true},
            "content": [{"type": "content", "content": {"type": "text", "text": "ACK-1"}}]
        })),
        msg("done"),
    ];
    let got = payloads(&peer_event_records(&updates));
    let kinds: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        vec!["peer_message", "peer_tool", "peer_message"],
        "{got:?}"
    );
    assert_eq!(got[1].1["title"], "call_mcp_tool");
    assert_eq!(got[1].1["status"], "completed");
    assert_eq!(got[1].1["output"], "ACK-1");
    assert_eq!(got[1].1["tool_call_id"], "tc-1");
    assert_eq!(got[1].1["raw_input"]["ServerName"], "oir");
    assert!(
        got[1]
            .1
            .get("raw_input")
            .and_then(|v| v.get("ignored"))
            .is_none()
    );
}

#[test]
fn peer_events_mapping_ignores_other_kinds_and_cleans_controls() {
    let updates = vec![
        frame(&json!({"sessionUpdate": "session_info_update", "title": "noise"})),
        frame(&json!({"sessionUpdate": "usage_update", "usage": {"inputTokens": 1}})),
        msg("a\u{1b}[31mb\u{0}c"),
        frame(&json!({"sessionUpdate": "config_option_update", "configOptions": []})),
    ];
    let got = payloads(&peer_event_records(&updates));
    assert_eq!(got.len(), 1, "{got:?}");
    // clean_controls drops ESC/NUL control chars (existing semantics).
    assert_eq!(got[0].1["text"], "a[31mbc");
    assert!(!got[0].1["text"].as_str().expect("text").contains('\u{1b}'));
}

#[test]
fn peer_events_mapping_idless_tool_calls_stay_separate() {
    let updates = vec![
        frame(&json!({"sessionUpdate": "tool_call", "title": "first", "rawInput": {"a": 1}})),
        frame(&json!({"sessionUpdate": "tool_call", "title": "second", "rawInput": {"b": 2}})),
        frame(&json!({
            "sessionUpdate": "tool_call_update", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": "OUT-2"}}]
        })),
        frame(&json!({
            "sessionUpdate": "tool_call_update", "status": "failed",
            "content": [{"type": "content", "content": {"type": "text", "text": "OUT-1"}}]
        })),
    ];
    let got = payloads(&peer_event_records(&updates));
    assert_eq!(got.len(), 2, "{got:?}");
    // An id-less update folds into the most recent id-less tool_call.
    assert_eq!(got[0].1["title"], "second");
    assert_eq!(got[0].1["status"], "completed");
    assert_eq!(got[0].1["output"], "OUT-2");
    assert_eq!(got[1].1["title"], "first");
    assert_eq!(got[1].1["status"], "failed");
    assert_eq!(got[1].1["output"], "OUT-1");
    assert!(got[0].1.get("tool_call_id").is_none(), "{got:?}");
}

#[test]
fn peer_events_mapping_folds_interleaved_tool_ids_independently() {
    let updates = vec![
        frame(&json!({"sessionUpdate": "tool_call", "toolCallId": "tc-1", "title": "one"})),
        frame(&json!({"sessionUpdate": "tool_call", "toolCallId": "tc-2", "title": "two"})),
        frame(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "tc-2", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": "OUT-2"}}]
        })),
        frame(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "tc-1", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": "OUT-1"}}]
        })),
    ];
    let got = payloads(&peer_event_records(&updates));
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].1["tool_call_id"], "tc-2");
    assert_eq!(got[0].1["title"], "two");
    assert_eq!(got[0].1["output"], "OUT-2");
    assert_eq!(got[1].1["tool_call_id"], "tc-1");
    assert_eq!(got[1].1["title"], "one");
    assert_eq!(got[1].1["output"], "OUT-1");
}

#[test]
fn peer_events_mapping_control_only_chunks_drop_the_message() {
    let updates = vec![
        msg("\u{1b}"),
        thought("\u{0}\u{1b}"),
        frame(&json!({"sessionUpdate": "tool_call", "toolCallId": "t", "title": "x"})),
        msg("\u{7}"),
    ];
    let got = payloads(&peer_event_records(&updates));
    // Cleaned-to-empty chunks must not land a blank peer_message.
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_tool");
}

#[test]
fn peer_events_mapping_missing_fields_never_panics() {
    let updates = vec![
        frame(&json!({})),
        frame(&json!({"sessionUpdate": "agent_message_chunk"})),
        frame(&json!({"sessionUpdate": "agent_thought_chunk", "content": {}})),
        frame(&json!({"sessionUpdate": "tool_call_update", "status": "failed"})),
        Value::Null,
        json!({}),
    ];
    let got = payloads(&peer_event_records(&updates));
    // Only the failed tool (empty id/title/output) survives; empty message dropped.
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_tool");
    assert_eq!(got[0].1["status"], "failed");
    assert_eq!(got[0].1["output"], "");
}

#[test]
fn peer_events_mapping_payload_has_no_foreign_keys() {
    let updates = vec![
        msg("hi"),
        frame(&json!({"sessionUpdate": "tool_call", "toolCallId": "t", "title": "x"})),
    ];
    for (_, payload) in payloads(&peer_event_records(&updates)) {
        for forbidden in ["stop_reason", "model", "usage", "external"] {
            assert!(payload.get(forbidden).is_none(), "{forbidden} in {payload}");
        }
    }
}

#[test]
fn peer_events_mapping_kind_constants() {
    assert_eq!(crate::kernel::types::kind::PEER_MESSAGE, "peer_message");
    assert_eq!(crate::kernel::types::kind::PEER_TOOL, "peer_tool");
    assert_eq!(crate::kernel::peer::KIND_MESSAGE, "peer_message");
    assert_eq!(crate::kernel::peer::KIND_TOOL, "peer_tool");
}
