//! Peer ACP updates -> peer_message/peer_tool event mapping (OIR-182 Step 1).
use super::super::session_report::peer_event_records;
use serde_json::{Value, json};
fn frame(update: &Value) -> Value {
    json!({ "params": { "update": update } })
}
fn msg(text: &str) -> Value {
    frame(&json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}))
}
fn thought(text: &str) -> Value {
    frame(&json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":text}}))
}
fn tool_call(id: &str, title: &str, raw: Option<Value>) -> Value {
    let mut u = json!({ "sessionUpdate": "tool_call", "title": title });
    if !id.is_empty() {
        u["toolCallId"] = json!(id);
    }
    if let Some(raw) = raw {
        u["rawInput"] = raw;
    }
    frame(&u)
}
fn tool_update(id: &str, status: &str, output: Option<&str>) -> Value {
    let mut u = json!({ "sessionUpdate": "tool_call_update", "status": status });
    if !id.is_empty() {
        u["toolCallId"] = json!(id);
    }
    if let Some(text) = output {
        u["content"] = json!([{"type":"content","content":{"type":"text","text":text}}]);
    }
    frame(&u)
}
fn map(updates: &[Value]) -> Vec<(String, Value)> {
    peer_event_records(updates)
        .iter()
        .map(|(k, p)| {
            (
                (*k).to_owned(),
                serde_json::from_str(p).expect("payload json"),
            )
        })
        .collect()
}
fn kinds_of(got: &[(String, Value)]) -> Vec<&str> {
    got.iter().map(|(k, _)| k.as_str()).collect()
}
#[test]
fn peer_events_mapping_concatenates_chunks_and_splits_thought() {
    let got = map(&[msg("Hel"), thought("think-"), msg("lo"), thought("ing")]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_message");
    assert_eq!(got[0].1["text"], "Hello");
    assert_eq!(got[0].1["thought"], "think-ing");
    let got = map(&[thought("solo")]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_message");
    assert_eq!(got[0].1["text"], "");
    assert_eq!(got[0].1["thought"], "solo");
    let tool = tool_call("tc-9", "run", Some(json!({"a": 1})));
    let got = map(&[thought("only-thought"), msg("before"), tool, msg("after")]);
    let __a = &kinds_of(&got);
    let __b = &vec!["peer_message", "peer_message", "peer_tool"];
    assert_eq!(__a, __b, "{got:?}");
    assert_eq!(got[0].1["text"], "before");
    assert_eq!(got[0].1["thought"], "only-thought");
    assert_eq!(got[1].1["text"], "after");
    assert!(got[1].1.get("thought").is_none(), "{got:?}");
    assert_eq!(got[2].1["title"], "run");
    assert_eq!(got[2].1["raw_input"]["a"], 1);
}
#[test]
fn peer_events_mapping_folds_tool_by_id_to_terminal() {
    let mut done = tool_update("tc-1", "completed", Some("ACK-1"));
    done["params"]["update"]["rawInput"] = json!({"ignored": true});
    let updates = [
        msg("FAKE-REPORT:"),
        tool_call("tc-1", "call_mcp_tool", Some(json!({"ServerName": "oir"}))),
        tool_update("tc-1", "in_progress", None),
        done,
        msg("done"),
    ];
    let got = map(&updates);
    let __a = &kinds_of(&got);
    let __b = &vec!["peer_message", "peer_tool", "peer_message"];
    assert_eq!(__a, __b, "{got:?}");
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
    let updates = [
        frame(&json!({"sessionUpdate": "session_info_update", "title": "noise"})),
        frame(&json!({"sessionUpdate": "usage_update", "usage": {"inputTokens": 1}})),
        msg("a\u{1b}[31mb\u{0}c"),
        frame(&json!({"sessionUpdate": "config_option_update",
    "configOptions": []})),
    ];
    let got = map(&updates);
    assert_eq!(got.len(), 1, "{got:?}");
    // clean_controls drops ESC/NUL control chars (existing semantics).
    assert_eq!(got[0].1["text"], "a[31mbc");
    assert!(!got[0].1["text"].as_str().expect("text").contains('\u{1b}'));
    let updates = [msg("hi"), tool_call("t", "x", None)];
    for (_, payload) in map(&updates) {
        for forbidden in ["stop_reason", "model", "usage", "external"] {
            assert!(payload.get(forbidden).is_none(), "{forbidden} in {payload}");
        }
    }
    assert_eq!(crate::kernel::types::kind::PEER_MESSAGE, "peer_message");
    assert_eq!(crate::kernel::types::kind::PEER_TOOL, "peer_tool");
    assert_eq!(crate::kernel::peer::KIND_MESSAGE, "peer_message");
    assert_eq!(crate::kernel::peer::KIND_TOOL, "peer_tool");
}
#[test]
fn peer_events_mapping_idless_tool_calls_stay_separate() {
    let updates = [
        tool_call("", "first", Some(json!({"a": 1}))),
        tool_call("", "second", Some(json!({"b": 2}))),
        tool_update("", "completed", Some("OUT-2")),
        tool_update("", "failed", Some("OUT-1")),
    ];
    let got = map(&updates);
    assert_eq!(got.len(), 2, "{got:?}");
    // An id-less update folds into the most recent id-less tool_call.
    assert_eq!(got[0].1["title"], "second");
    assert_eq!(got[0].1["status"], "completed");
    assert_eq!(got[0].1["output"], "OUT-2");
    assert_eq!(got[1].1["title"], "first");
    assert_eq!(got[1].1["status"], "failed");
    assert_eq!(got[1].1["output"], "OUT-1");
    assert!(got[0].1.get("tool_call_id").is_none(), "{got:?}");
    let updates = [
        tool_call("tc-1", "one", None),
        tool_call("tc-2", "two", None),
        tool_update("tc-2", "completed", Some("OUT-2")),
        tool_update("tc-1", "completed", Some("OUT-1")),
    ];
    let got = map(&updates);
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
    let updates = [
        msg("\u{1b}"),
        thought("\u{0}\u{1b}"),
        tool_call("t", "x", None),
        msg("\u{7}"),
    ];
    let got = map(&updates);
    // Cleaned-to-empty chunks must not land a blank peer_message.
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_tool");
    let updates = [
        frame(&json!({})),
        frame(&json!({"sessionUpdate": "agent_message_chunk"})),
        frame(&json!({"sessionUpdate": "agent_thought_chunk", "content": {}})),
        frame(&json!({"sessionUpdate": "tool_call_update", "status": "failed"})),
        Value::Null,
        json!({}),
    ];
    let got = map(&updates);
    // Only the failed tool (empty id/title/output) survives; empty message dropped.
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "peer_tool");
    assert_eq!(got[0].1["status"], "failed");
    assert_eq!(got[0].1["output"], "");
}
