use super::{
    CostLine, ErrorKind, Line, Request, RunOverrides, RunPrompt, SessionLine, UsageLine, VERSION,
    decode_line, decode_request, encode_line, encode_request,
};
use crate::kernel::stats::SessionStats;
use crate::kernel::turn::TurnEvent;
use serde_json::json;
use std::collections::BTreeMap;
fn roundtrip_line(line: &Line) -> Line {
    let encoded = encode_line(line).expect("encode line");
    let __a = !encoded.contains('\n');
    assert!(__a, "lines must be single-line: {encoded}");
    decode_line(&encoded).expect("decode line")
}
fn usage() -> UsageLine {
    UsageLine {
        input_tokens: 3,
        output_tokens: 2,
        cache_read_tokens: 1,
        cache_write_tokens: 0,
    }
}
#[test]
fn proto_request_roundtrip() {
    let mut env = BTreeMap::new();
    env.insert("OIR_CONFIG_DIR".to_owned(), "/tmp/cfg".to_owned());
    let req = Request::Run {
        version: VERSION.to_owned(),
        cwd: "/tmp/work".to_owned(),
        overrides: RunOverrides {
            model: Some("group/flash".to_owned()),
            output_format: Some("json".to_owned()),
            ..RunOverrides::default()
        },
        prompt: RunPrompt {
            prefix: "pre".to_owned(),
            base: "hello".to_owned(),
            image_count: 0,
        },
        env,
    };
    let encoded = encode_request(&req).expect("encode request");
    assert!(encoded.contains("\"type\":\"run\""), "{encoded}");
    assert_eq!(decode_request(&encoded).expect("decode request"), req);
}
#[test]
fn proto_from_event_inner_tool_call() {
    for is_error in [false, true] {
        let line = Line::from_event(
            "s1",
            &TurnEvent::InnerToolCall {
                name: "read".to_owned(),
                input: json!({"path": "a.txt"}),
                is_error,
            },
        );
        assert_eq!(
            line,
            Line::InnerToolCall {
                session_id: "s1".to_owned(),
                name: "read".to_owned(),
                input: json!({"path": "a.txt"}),
                is_error,
            },
            "from_event is_error={is_error}"
        );
        let encoded = encode_line(&line).expect("encode inner line");
        let __a = encoded.contains(&format!("\"is_error\":{is_error}"));
        assert!(__a, "wire carries is_error: {encoded}");
        assert_eq!(roundtrip_line(&line), line, "roundtrip is_error={is_error}");
    }
}
#[test]
fn proto_each_line_roundtrips() {
    let usage = usage();
    let lines = vec![
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "hi".to_owned(),
        },
        Line::ToolCall {
            session_id: "s1".to_owned(),
            id: "c1".to_owned(),
            name: "read".to_owned(),
            input: json!({"path": "a.txt"}),
        },
        Line::InnerToolCall {
            session_id: "s1".to_owned(),
            name: "bash".to_owned(),
            input: json!({"command": "echo hi"}),
            is_error: true,
        },
        Line::ToolResult {
            session_id: "s1".to_owned(),
            id: "c1".to_owned(),
            name: "read".to_owned(),
            content: "ok".to_owned(),
            is_error: false,
        },
        Line::TurnEnd {
            session_id: "s1".to_owned(),
            stop_reason: Some("stop".to_owned()),
            steps: 1,
            usage,
        },
        Line::Result {
            session_id: "s1".to_owned(),
            model: "group/flash".to_owned(),
            model_name: "group/flash".to_owned(),
            stop_reason: Some("stop".to_owned()),
            is_error: false,
            error: None,
            result: "hi".to_owned(),
            report_path: "/tmp/oir/agent-0123abcd-report.md".to_owned(),
            steps: 1,
            stats: SessionStats::default(),
            usage,
            cost: CostLine::default(),
        },
        Line::Error {
            kind: ErrorKind::Config,
            message: "bad config".to_owned(),
        },
        Line::Shutdown,
    ];
    for line in &lines {
        assert_eq!(&roundtrip_line(line), line, "roundtrip {line:?}");
    }
    let result_json: serde_json::Value =
        serde_json::from_str(&encode_line(&lines[5]).expect("encode result")).expect("json");
    assert_eq!(result_json["type"], "result");
    assert_eq!(result_json["cost"]["cacheRead"], 0.0);
    let __a = &result_json["report_path"];
    let __b = &"/tmp/oir/agent-0123abcd-report.md";
    assert_eq!(__a, __b);
}
#[test]
fn proto_shutdown_request_roundtrip() {
    let encoded = encode_request(&Request::Shutdown).expect("encode shutdown");
    assert_eq!(encoded, r#"{"type":"shutdown"}"#);
    let __h1 = decode_request(&encoded).expect("decode shutdown");
    assert_eq!(__h1, Request::Shutdown);
    let __a = roundtrip_line(&Line::Shutdown);
    assert_eq!(__a, Line::Shutdown, "shutdown ack must roundtrip");
}
#[test]
fn proto_control_requests_and_lines_roundtrip() {
    let s1 = || "s1".to_owned();
    let reqs = vec![
        Request::Steer {
            session_id: s1(),
            text: "focus".to_owned(),
        },
        Request::Queue {
            session_id: s1(),
            text: "later".to_owned(),
        },
        Request::Stop { session_id: s1() },
        Request::List,
        Request::Show { session_id: s1() },
    ];
    for req in reqs {
        let encoded = encode_request(&req).expect("encode request");
        let __h2 = decode_request(&encoded).expect("decode request");
        assert_eq!(__h2, req, "request roundtrip");
    }
    let encoded = encode_request(&Request::Steer {
        session_id: s1(),
        text: "x".to_owned(),
    })
    .unwrap();
    assert!(encoded.contains("\"type\":\"steer\""), "{encoded}");
    let __a = encode_request(&Request::List).unwrap();
    assert_eq!(__a, r#"{"type":"list"}"#);
    let session = SessionLine {
        id: s1(),
        title: "t".to_owned(),
        cwd: "/tmp".to_owned(),
        created_ns: 1,
        updated_ns: 2,
        events: 3,
        state: "idle".to_owned(),
        stop_reason: Some("cancelled".to_owned()),
        model: Some("group/flash".to_owned()),
        usage: UsageLine::default(),
        cost: None,
        stats: SessionStats::default(),
        peer_events: vec![crate::client::daemon::proto::PeerEventLine {
            kind: "peer_message".to_owned(),
            text: "hello".to_owned(),
        }],
    };
    for line in [
        Line::Ack {
            action: "steered".to_owned(),
            session_id: s1(),
        },
        Line::Sessions {
            sessions: vec![session.clone()],
        },
        Line::Session { session },
    ] {
        assert_eq!(roundtrip_line(&line), line, "control line roundtrip");
    }
}
#[test]
fn proto_rejects_unknown_type() {
    let err = decode_line(r#"{"type":"bogus","session_id":"s"}"#).expect_err("unknown type");
    let __h3 = err.0.contains("bogus") || err.0.contains("unknown");
    assert!(__h3, "{err}");
    let err_req = decode_request(r#"{"type":"bogus"}"#).expect_err("unknown request");
    let __h4 = err_req.0.contains("bogus") || err_req.0.contains("unknown");
    assert!(__h4, "{err_req}");
}
#[test]
fn proto_decodes_old_daemon_session_without_peer_events() {
    // An old daemon omits peer_events entirely; #[serde(default)] fills
    // it in, and a normal session never serializes an empty key.
    let old = r#"{"type":"session","session":{"id":"s1","created_ns":1,"state":"idle"}}"#;
    let line = decode_line(old).expect("decode old session line");
    let Line::Session { session } = line else {
        panic!("expected session line");
    };
    assert!(session.peer_events.is_empty(), "{session:?}");
    let encoded = encode_line(&Line::Session { session }).expect("encode");
    assert!(!encoded.contains("peer_events"), "{encoded}");
}
#[test]
fn proto_version_constant_non_empty() {
    assert!(!VERSION.is_empty(), "crate version must be set");
    assert!(VERSION.chars().any(|c| c.is_ascii_digit()), "{VERSION}");
}
