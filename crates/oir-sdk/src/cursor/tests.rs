use super::*;
use crate::types::StreamEvent;
use serde_json::json;

fn event(id: Option<&str>, session: Option<&str>, seq: Option<i64>) -> StreamEvent {
    StreamEvent {
        id: id.map(str::to_owned),
        global_id: None,
        event: "message".to_owned(),
        data: json!({}),
        raw: "{}".to_owned(),
        session_id: session.map(str::to_owned),
        seq,
    }
}

#[test]
fn id_greater_is_numeric_first_then_lexical() {
    assert!(id_greater("10", "9"));
    assert!(!id_greater("9", "10"));
    assert!(id_greater("42", "41"));
    assert!(!id_greater("41", "41"));
    assert!(id_greater("b", "a"));
    assert!(!id_greater("a", "b"));
    assert!(!id_greater("10", "9a"));
    assert!(id_greater("9a", "10"));
}

#[test]
fn id_greater_documented_narrowing_hex_is_lexical() {
    // Panel idGreater uses JS Number(), where "0x10" is 16; here ids are
    // compared lexically unless both parse as finite decimals, matching
    // the decimal-i64 daemon wire and the TS fallback.
    assert!(!id_greater("0x10", "9"));
    assert!(id_greater("9", "0x10"));
    assert!(!id_greater("0b11", "2"));
    assert!(id_greater("2", "0b11"));
    // Decimal and exponent forms still compare numerically.
    assert!(id_greater("16", "9"));
    assert!(id_greater("1e3", "999"));
}

#[test]
fn cursor_state_advances_max_monotonically() {
    let mut state = CursorState::default();
    state.observe(&event(Some("5"), Some("s1"), Some(2)));
    state.observe(&event(Some("3"), Some("s1"), Some(1)));
    state.observe(&event(Some("12"), Some("s1"), Some(4)));
    state.observe(&event(Some("11"), Some("s2"), Some(7)));
    assert_eq!(state.last_event_id(), Some("12"));
    assert_eq!(state.seq_for("s1"), Some(4));
    assert_eq!(state.seq_for("s2"), Some(7));
    assert_eq!(state.seq_for("missing"), None);
}

#[test]
fn cursor_state_seeds_from_resume_and_global_mode_strips_since_seq() {
    let base = StreamResume {
        since_id: Some("41".to_owned()),
        last_event_id: Some("42".to_owned()),
        session_id: None,
        since_seq: Some(9),
    };
    let mut state = CursorState::new(Some(&base));
    assert_eq!(state.last_event_id(), Some("42"));
    let current = state.current_resume(Some(&base));
    assert_eq!(current.last_event_id.as_deref(), Some("42"));
    assert_eq!(current.session_id, None);
    assert_eq!(current.since_seq, None);
    state.observe(&event(Some("50"), Some("s1"), Some(3)));
    let current = state.current_resume(Some(&base));
    assert_eq!(current.last_event_id.as_deref(), Some("50"));
    let session_base = StreamResume::session("s1", 1);
    let current = state.current_resume(Some(&session_base));
    assert_eq!(current.session_id.as_deref(), Some("s1"));
    assert_eq!(current.since_seq, Some(3));
}

#[test]
fn stream_request_global_and_per_session() -> Result<(), String> {
    let req = build_stream_request(Some(&StreamResume::global("41"))).map_err(|e| e.to_string())?;
    assert_eq!(req.query, vec![("since_id".to_owned(), "41".to_owned())]);
    assert_eq!(req.header_value(), Some("41"));
    assert_eq!(
        req.url("http://127.0.0.1:8787/"),
        "http://127.0.0.1:8787/api/stream?since_id=41"
    );
    assert_eq!(
        req.url("http://127.0.0.1:8787"),
        "http://127.0.0.1:8787/api/stream?since_id=41"
    );
    let per_session = StreamResume::session("s 1", 9).with_since_id("41");
    let req = build_stream_request(Some(&per_session)).map_err(|e| e.to_string())?;
    assert_eq!(
        req.query,
        vec![
            ("session_id".to_owned(), "s 1".to_owned()),
            ("since_seq".to_owned(), "9".to_owned()),
            ("since_id".to_owned(), "41".to_owned()),
        ]
    );
    assert_eq!(
        req.url("http://127.0.0.1:8787"),
        "http://127.0.0.1:8787/api/stream?session_id=s+1&since_seq=9&since_id=41"
    );
    assert_eq!(req.header_value(), Some("41"));
    let empty = build_stream_request(None).map_err(|e| e.to_string())?;
    assert_eq!(empty.query, Vec::new());
    assert_eq!(empty.url("http://h"), "http://h/api/stream");
    assert_eq!(empty.header_value(), None);
    Ok(())
}

#[test]
fn last_event_id_is_preferred_over_since_id() -> Result<(), String> {
    let resume = StreamResume::global("41").with_last_event_id("42");
    let req = build_stream_request(Some(&resume)).map_err(|e| e.to_string())?;
    assert_eq!(req.query, vec![("since_id".to_owned(), "42".to_owned())]);
    assert_eq!(req.header_value(), Some("42"));
    Ok(())
}

#[test]
fn bare_since_seq_is_rejected_with_daemon_message() {
    let resume = StreamResume {
        since_id: None,
        last_event_id: None,
        session_id: None,
        since_seq: Some(9),
    };
    let err = build_stream_request(Some(&resume));
    match err {
        Err(SdkError::BadRequest(msg)) => {
            assert_eq!(msg, BARE_SINCE_SEQ_MESSAGE);
            assert_eq!(
                msg,
                "since_seq is a per-session cursor: pass session_id with since_seq, \
                     or resume the global stream with Last-Event-ID / since_id"
            );
        }
        other => assert!(other.is_ok(), "expected BadRequest, got {other:?}"),
    }
    let err = build_stream_request(Some(&StreamResume {
        session_id: Some(String::new()),
        since_seq: Some(9),
        ..StreamResume::default()
    }));
    assert!(matches!(err, Err(SdkError::BadRequest(_))));
    assert_eq!(err.err().and_then(|e| e.status()), Some(400));
}
