use super::*;
use serde::de::DeserializeOwned;
use serde_json::json;

fn round_trip<T>(value: &Value) -> Result<(), String>
where
    T: Serialize + DeserializeOwned,
{
    let parsed: T = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    let back = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    assert_eq!(&back, value);
    Ok(())
}

#[test]
fn session_summary_round_trips_daemon_json() -> Result<(), String> {
    let v = json!({
        "id": "s1", "created_ns": 1_i64, "updated_ns": 2_i64, "head": 7_i64,
        "head_seq": 3_i64, "cwd": "/tmp/w", "title": "t", "n_events": 3_i64,
        "parent_session": "", "root_session": "s1", "spawn_event": null,
        "agent": "default", "name": "", "model": "", "effort": "",
        "tokens_in_total": 10_i64, "tokens_out_total": 20_i64, "cost_micro_total": 30_i64
    });
    round_trip::<SessionSummary>(&v)
}

#[test]
fn session_event_round_trips_with_parsed_and_raw_payload() -> Result<(), String> {
    let parsed = json!({
        "id": 5_i64, "parent_id": null, "session_id": "s1", "seq": 2_i64, "depth": 0_i64,
        "ts_ns": 99_i64, "kind": "assistant", "job_status": null, "job_ref": null,
        "tokens_in": 1_i64, "tokens_out": 2_i64, "cost_micro": 3_i64, "tainted": false,
        "payload": {"content": "hi"}
    });
    round_trip::<SessionEvent>(&parsed)?;
    let raw = json!({
        "id": 6_i64, "parent_id": 5_i64, "session_id": "s1", "seq": 3_i64, "depth": 1_i64,
        "ts_ns": 100_i64, "kind": "note", "job_status": "running", "job_ref": 42_i64,
        "tokens_in": 0_i64, "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": true,
        "payload": "raw non-json"
    });
    round_trip::<SessionEvent>(&raw)
}

#[test]
fn response_envelopes_round_trip() -> Result<(), String> {
    let summary = json!({
        "id": "s1", "created_ns": 1_i64, "updated_ns": 2_i64, "head": null,
        "head_seq": 0_i64, "cwd": "", "title": "", "n_events": 0_i64,
        "parent_session": "", "root_session": "s1", "spawn_event": null,
        "agent": "", "name": "", "model": "", "effort": "",
        "tokens_in_total": 0_i64, "tokens_out_total": 0_i64, "cost_micro_total": 0_i64
    });
    round_trip::<SessionsResponse>(&json!({"sessions": [summary], "count": 1_i64}))?;
    round_trip::<SessionEventsResponse>(&json!({
        "session_id": "s1", "since_seq": 0_i64, "events": [], "next_since_seq": 0_i64,
        "has_more": false
    }))?;
    round_trip::<HealthResponse>(&json!({"status": "ok", "version": "0.0.16"}))?;
    round_trip::<VersionResponse>(&json!({"version": "0.0.16"}))?;
    round_trip::<SessionJobsResponse>(&json!({
        "root_session": "s1", "root": null, "sessions": [], "jobs": [], "tree": []
    }))
}

#[test]
fn job_tree_round_trips() -> Result<(), String> {
    let job = json!({
        "spawn_event_id": 9_i64, "session_id": "s2", "parent_session": "s1",
        "root_session": "s1", "kind": "subagent", "agent": "default", "name": "n",
        "status": "done", "created_ns": 1_i64, "updated_ns": 2_i64, "ended_ns": null,
        "n_events": 4_i64
    });
    let node = json!({"job": job, "session": null, "children": []});
    round_trip::<JobTreeNode>(&node)?;
    round_trip::<JobInfo>(&node["job"])
}

#[test]
fn agui_event_round_trips_text_and_custom_shapes() -> Result<(), String> {
    let text = json!({
        "id": 41_i64, "event_id": 41_i64, "session_id": "s1", "threadId": "s1",
        "seq": 2_i64, "ts_ns": 1700_i64, "kind": "assistant", "parent_id": null,
        "depth": 0_i64, "job_status": null, "job_ref": null, "tokens_in": 0_i64,
        "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": false,
        "payload": {"content": "hello"}, "type": "TEXT_MESSAGE_CONTENT",
        "role": "assistant", "messageId": "s1:2", "contentDelta": "hello"
    });
    round_trip::<AgUiEvent>(&text)?;
    let custom = json!({
        "id": 42_i64, "event_id": 42_i64, "session_id": "s1", "threadId": "s1",
        "seq": 3_i64, "ts_ns": 1701_i64, "kind": "note", "parent_id": 41_i64,
        "depth": 1_i64, "job_status": "running", "job_ref": 7_i64, "tokens_in": 1_i64,
        "tokens_out": 2_i64, "cost_micro": 3_i64, "tainted": true,
        "payload": {"a": 1}, "type": "CUSTOM", "name": "note", "value": {"a": 1}
    });
    round_trip::<AgUiEvent>(&custom)
}

#[test]
fn agui_event_custom_null_value_round_trips() -> Result<(), String> {
    let custom = json!({
        "id": 43_i64, "event_id": 43_i64, "session_id": "s1", "threadId": "s1",
        "seq": 4_i64, "ts_ns": 1702_i64, "kind": "note", "parent_id": null,
        "depth": 0_i64, "job_status": null, "job_ref": null, "tokens_in": 0_i64,
        "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": false,
        "payload": null, "type": "CUSTOM", "name": "note", "value": null
    });
    round_trip::<AgUiEvent>(&custom)?;
    let parsed: AgUiEvent = serde_json::from_value(custom).map_err(|e| e.to_string())?;
    assert_eq!(parsed.value, Some(Value::Null));
    // Absent key stays None and is not serialized.
    let text = json!({
        "id": 44_i64, "event_id": 44_i64, "session_id": "s1", "threadId": "s1",
        "seq": 5_i64, "ts_ns": 1703_i64, "kind": "assistant", "parent_id": null,
        "depth": 0_i64, "job_status": null, "job_ref": null, "tokens_in": 0_i64,
        "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": false,
        "payload": "hi", "type": "TEXT_MESSAGE_CONTENT", "role": "assistant"
    });
    round_trip::<AgUiEvent>(&text)?;
    let parsed: AgUiEvent = serde_json::from_value(text).map_err(|e| e.to_string())?;
    assert_eq!(parsed.value, None);
    Ok(())
}

#[test]
fn agui_event_requires_type_and_has_no_event_field() -> Result<(), String> {
    let missing = json!({
        "id": 1_i64, "event_id": 1_i64, "session_id": "s1", "threadId": "s1",
        "seq": 0_i64, "ts_ns": 0_i64, "kind": "note", "parent_id": null,
        "depth": 0_i64, "job_status": null, "job_ref": null, "tokens_in": 0_i64,
        "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": false,
        "payload": null
    });
    assert!(serde_json::from_value::<AgUiEvent>(missing).is_err());
    let with_event = json!({
        "id": 1_i64, "event_id": 1_i64, "session_id": "s1", "threadId": "s1",
        "seq": 0_i64, "ts_ns": 0_i64, "kind": "note", "parent_id": null,
        "depth": 0_i64, "job_status": null, "job_ref": null, "tokens_in": 0_i64,
        "tokens_out": 0_i64, "cost_micro": 0_i64, "tainted": false,
        "payload": null, "type": "CUSTOM", "event": "ignored"
    });
    let parsed: AgUiEvent = serde_json::from_value(with_event).map_err(|e| e.to_string())?;
    assert_eq!(parsed.event_type, "CUSTOM");
    let back = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    assert!(back.get("event").is_none());
    assert_eq!(back["type"], json!("CUSTOM"));
    Ok(())
}

#[test]
fn sse_frame_and_stream_event_omit_absent_optionals() -> Result<(), String> {
    let frame: SseFrame = serde_json::from_value(json!({"event": "message", "data": "hi"}))
        .map_err(|e| e.to_string())?;
    assert_eq!(frame.id, None);
    assert_eq!(
        serde_json::to_value(&frame).map_err(|e| e.to_string())?,
        json!({"event": "message", "data": "hi"})
    );
    let with_id: SseFrame = serde_json::from_value(json!({"id": "41", "event": "X", "data": "hi"}))
        .map_err(|e| e.to_string())?;
    assert_eq!(
        serde_json::to_value(&with_id).map_err(|e| e.to_string())?,
        json!({"id": "41", "event": "X", "data": "hi"})
    );
    let sample = json!({
        "id": "41", "globalId": 41_i64, "event": "TEXT_MESSAGE_CONTENT",
        "data": {"contentDelta": "hi"}, "raw": "{\"contentDelta\":\"hi\"}",
        "sessionId": "s1", "seq": 2_i64
    });
    let ev: StreamEvent = serde_json::from_value(sample.clone()).map_err(|e| e.to_string())?;
    assert_eq!(ev.global_id, Some(41));
    assert_eq!(ev.session_id.as_deref(), Some("s1"));
    assert_eq!(ev.seq, Some(2));
    round_trip::<StreamEvent>(&sample)
}
