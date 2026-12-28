use serde_json::json;

use super::HostTurn;
use crate::client::daemon::proto::Line;

#[test]
fn message_chunks_stream_and_thoughts_are_dropped() {
    let mut turn = HostTurn::default();
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hel"}}),
    );
    assert_eq!(
        lines,
        vec![Line::TextDelta {
            session_id: "sid".to_owned(),
            text: "hel".to_owned()
        }]
    );
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "lo"}}),
    );
    assert_eq!(lines.len(), 1);
    assert_eq!(turn.text(), "hello");
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "hmm"}}),
    );
    assert_eq!(lines, Vec::<Line>::new());
    assert_eq!(turn.text(), "hello");
}

#[test]
fn tool_calls_map_to_tool_lines() {
    let mut turn = HostTurn::default();
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "read_file", "rawInput": {"path": "a"}}),
    );
    assert_eq!(
        lines,
        vec![Line::ToolCall {
            session_id: "sid".to_owned(),
            id: "t1".to_owned(),
            name: "read_file".to_owned(),
            input: json!({"path": "a"}),
        }]
    );
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "in_progress"}),
    );
    assert!(matches!(&lines[0], Line::InnerToolCall { name, .. } if name == "read_file"));
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "ok"}}]}),
    );
    assert_eq!(
        lines,
        vec![Line::ToolResult {
            session_id: "sid".to_owned(),
            id: "t1".to_owned(),
            name: "read_file".to_owned(),
            content: "ok".to_owned(),
            is_error: false,
        }]
    );
    let lines = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed"}),
    );
    assert!(matches!(&lines[0], Line::ToolResult { is_error: true, .. }));
}

#[test]
fn usage_and_result_line_carry_totals() {
    let mut turn = HostTurn::default();
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "done"}}),
    );
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "usage_update", "usage": {"inputTokens": 10, "outputTokens": 5}}),
    );
    let line = turn.result_line(
        "sid",
        "m/one",
        "One",
        &json!({"stopReason": "end_turn", "usage": {"inputTokens": 2, "cacheReadTokens": 7}}),
    );
    match line {
        Line::Result {
            stop_reason,
            is_error,
            result,
            usage,
            ..
        } => {
            assert_eq!(stop_reason.as_deref(), Some("end_turn"));
            assert!(!is_error);
            assert_eq!(result, "done");
            assert_eq!(usage.input_tokens, 12);
            assert_eq!(usage.output_tokens, 5);
            assert_eq!(usage.cache_read_tokens, 7);
        }
        other => panic!("expected Result, got {other:?}"),
    }
}
