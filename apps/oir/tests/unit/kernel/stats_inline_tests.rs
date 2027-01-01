use super::*;
use crate::kernel::store::{AppendOptions, SessionOptions};
const A_TOOL: &str = r#"{"content":[{"type":"tool_use","id":"c1","name":"codemode","input":{}}],"stop_reason":"tool_use"}"#;
const A_DONE: &str = r#"{"content":[],"stop_reason":"end_turn"}"#;
const T_INNER: &str = r#"{"tool_use_id":"c1","content":"bad","is_error":true,"stats":{"tool_calls":3,"tool_errors":1,"poll_calls":2}}"#;

fn ev(kind: &str, payload: &str) -> Event {
    crate::kernel::mcp::tests::fixtures::event_in("", kind, payload)
}
fn mem_store() -> (Store, String) {
    let mut s = Store::open(":memory:").unwrap();
    let sid = s.create_session("/tmp", SessionOptions::default()).unwrap();
    (s, sid)
}
fn snap(s: &Store, sid: &str) -> (HeadMark, SessionStats) {
    (s.head_mark(sid).unwrap(), SessionStats::of_session(s, sid))
}
fn counts(s: &SessionStats) -> (u64, u64, u64, u64, u64, u64, u64) {
    (
        s.steps,
        s.tool_calls,
        s.tool_errors,
        s.inner_tool_calls,
        s.inner_tool_errors,
        s.poll_calls,
        s.retries,
    )
}
fn add(s: &mut Store, sid: &str, kind: &str, payload: &str) -> Event {
    s.append(sid, kind, payload, AppendOptions::default())
        .unwrap()
}
fn remove_db(path: &std::path::Path) {
    let p = path.display();
    let _ = [format!("{p}"), format!("{p}-wal"), format!("{p}-shm")].map(std::fs::remove_file);
}
#[test]
fn stats_derive_from_events() {
    let assistant = r#"{"content":[{"type":"tool_use","id":"c1","name":"codemode","input":{}},{"type":"tool_use","id":"c2","name":"process","input":{"action":"status"}}],"stop_reason":"tool_use"}"#;
    let result = r#"{"tool_use_id":"c1","content":"ok","is_error":false,"stats":{"tool_calls":3,"tool_errors":1,"poll_calls":2}}"#;
    let err = r#"{"tool_use_id":"c2","content":"bad","is_error":true}"#;
    let events = vec![
        ev(kind::ASSISTANT, assistant),
        ev(kind::TOOL_RESULT, result),
        ev(kind::TOOL_RESULT, err),
        ev(kind::RETRY, r#"{"retries":2}"#),
        ev(
            kind::ASSISTANT,
            r#"{"content":[],"stop_reason":"end_turn"}"#,
        ),
    ];
    let stats = SessionStats::from_events(&events);
    assert_eq!(
        (stats.steps, stats.tool_calls, stats.tool_errors),
        (2, 2, 1)
    );
    assert_eq!(stats.inner_tool_calls, 3);
    assert_eq!(stats.inner_tool_errors, 1);
    assert_eq!(stats.poll_calls, 3);
    assert_eq!(stats.retries, 2);
    assert_eq!(stats.stop_reasons.get("tool_use"), Some(&1));
    assert_eq!(stats.stop_reasons.get("end_turn"), Some(&1));
    let before = SessionStats::from_events(&events[..2]);
    let delta = stats.since(&before);
    assert_eq!((delta.steps, delta.tool_errors, delta.retries), (1, 1, 2));
    assert_eq!(delta.stop_reasons.get("end_turn"), Some(&1));
    assert!(!delta.stop_reasons.contains_key("tool_use"));
}
#[test]
fn inner_stats_record_call_marks_polls() {
    let mut inner = InnerStats::default();
    inner.record_call("process", &serde_json::json!({"action":"status"}));
    inner.record_call("process", &serde_json::json!({"action":"list"}));
    inner.record_call("process", &serde_json::json!({"action":"kill"}));
    inner.record_call("read", &serde_json::json!({"path":"a"}));
    inner.record_error();
    assert_eq!(inner.tool_calls, 4);
    assert_eq!(inner.poll_calls, 2);
    assert_eq!(inner.tool_errors, 1);
    assert!(!inner.is_zero());
}
#[test]
fn delta_since_tip_growth_is_incremental() {
    let (mut s, sid) = mem_store();
    add(&mut s, &sid, kind::ASSISTANT, A_TOOL);
    let (mark, before) = snap(&s, &sid);
    assert!(mark.tip());
    add(&mut s, &sid, kind::ASSISTANT, A_TOOL);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    add(&mut s, &sid, kind::RETRY, r#"{"retries":2}"#);
    let new = s.events_since_mark(&sid, mark).unwrap().unwrap();
    assert_eq!(new.len(), 3);
    let delta = SessionStats::delta_since(&s, &sid, mark, &before);
    assert_eq!(delta, SessionStats::from_events(&new));
    assert_eq!(delta, SessionStats::of_session(&s, &sid).since(&before));
    assert_eq!(counts(&delta), (1, 1, 1, 3, 1, 2, 2));
    assert_eq!(delta.stop_reasons.get("tool_use"), Some(&1));
}
#[test]
fn delta_since_rewind_falls_back_to_snapshot_diff() {
    let (mut s, sid) = mem_store();
    let first = add(&mut s, &sid, kind::ASSISTANT, A_TOOL);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    let (mark, before) = snap(&s, &sid);
    assert!(mark.tip());
    s.set_head(&sid, Some(first.id)).unwrap();
    assert_eq!(s.events_since_mark(&sid, mark).unwrap(), None);
    add(&mut s, &sid, kind::RETRY, r#"{"retries":2}"#);
    add(&mut s, &sid, kind::ASSISTANT, A_DONE);
    let delta = SessionStats::delta_since(&s, &sid, mark, &before);
    assert_eq!(delta, SessionStats::of_session(&s, &sid).since(&before));
    assert_eq!(counts(&delta), (1, 0, 0, 0, 0, 0, 2));
    assert_eq!(delta.stop_reasons.get("end_turn"), Some(&1));
    assert!(!delta.stop_reasons.contains_key("tool_use"));
    let (mark2, before2) = snap(&s, &sid);
    assert!(mark2.tip());
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    let d2 = SessionStats::delta_since(&s, &sid, mark2, &before2);
    assert_eq!(d2, SessionStats::of_session(&s, &sid).since(&before2));
    assert_eq!(counts(&d2), (0, 0, 1, 3, 1, 2, 0));
}
#[test]
fn delta_since_non_tip_mark_falls_back() {
    let (mut s, sid) = mem_store();
    let first = add(&mut s, &sid, kind::ASSISTANT, A_TOOL);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    add(&mut s, &sid, kind::RETRY, r#"{"retries":1}"#);
    s.set_head(&sid, Some(first.id)).unwrap();
    let (mark, before) = snap(&s, &sid);
    assert!(!mark.tip());
    assert_eq!(s.events_since_mark(&sid, mark).unwrap(), None);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    let delta = SessionStats::delta_since(&s, &sid, mark, &before);
    assert_eq!(delta, SessionStats::of_session(&s, &sid).since(&before));
    assert_eq!(counts(&delta), (0, 0, 1, 3, 1, 2, 0));
}
#[test]
fn delta_since_reopened_store_falls_back() {
    let path = std::env::temp_dir().join(format!("oir-stats-{}.db", std::process::id()));
    let mut s = Store::open(&path).unwrap();
    let sid = s.create_session("/tmp", SessionOptions::default()).unwrap();
    add(&mut s, &sid, kind::ASSISTANT, A_TOOL);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    add(&mut s, &sid, kind::RETRY, r#"{"retries":2}"#);
    s.flush().unwrap();
    drop(s);
    let mut s = Store::open(&path).unwrap();
    let (mark, before) = snap(&s, &sid);
    assert!(!mark.tip());
    assert_eq!(s.events_since_mark(&sid, mark).unwrap(), None);
    add(&mut s, &sid, kind::ASSISTANT, A_DONE);
    add(&mut s, &sid, kind::TOOL_RESULT, T_INNER);
    let delta = SessionStats::delta_since(&s, &sid, mark, &before);
    assert_eq!(delta, SessionStats::of_session(&s, &sid).since(&before));
    assert_eq!(counts(&delta), (1, 0, 1, 3, 1, 2, 0));
    assert_eq!(delta.stop_reasons.get("end_turn"), Some(&1));
    drop(s);
    remove_db(&path);
}
