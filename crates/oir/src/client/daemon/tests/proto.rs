use std::collections::BTreeMap;

use serde_json::json;

use super::{
    CostLine, ErrorKind, Line, Request, RunOverrides, RunPrompt, SessionLine, UsageLine, VERSION,
    decode_line, decode_request, encode_line, encode_request,
};
use crate::kernel::stats::SessionStats;
use crate::kernel::turn::TurnEvent;

fn roundtrip_line(line: &Line) -> Line {
    let encoded = encode_line(line).expect("encode line");
    assert!(
        !encoded.contains('\n'),
        "lines must be single-line: {encoded}"
    );
    decode_line(&encoded).expect("decode line")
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
            }
        );
        let encoded = encode_line(&line).expect("encode inner line");
        assert!(
            encoded.contains(&format!("\"is_error\":{is_error}")),
            "wire carries is_error: {encoded}"
        );
        assert_eq!(roundtrip_line(&line), line);
    }
}

#[test]
fn proto_each_line_roundtrips() {
    let usage = UsageLine {
        input_tokens: 3,
        output_tokens: 2,
        cache_read_tokens: 1,
        cache_write_tokens: 0,
    };
    let cost = CostLine {
        input: 0.0,
        output: 0.0,
        cache_read: 0.0,
        cache_write: 0.0,
        total: 0.0,
    };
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
            cost,
        },
        Line::Warning {
            message: "oir: warn".to_owned(),
        },
        Line::Error {
            kind: ErrorKind::Config,
            message: "bad config".to_owned(),
        },
        Line::Shutdown,
    ];
    for line in &lines {
        assert_eq!(&roundtrip_line(line), line);
    }
    let result_json: serde_json::Value =
        serde_json::from_str(&encode_line(&lines[5]).expect("encode result")).expect("json");
    assert_eq!(result_json["type"], "result");
    assert_eq!(result_json["cost"]["cacheRead"], 0.0);
    assert_eq!(
        result_json["report_path"],
        "/tmp/oir/agent-0123abcd-report.md"
    );
}

#[test]
fn proto_shutdown_request_roundtrip() {
    let encoded = encode_request(&Request::Shutdown).expect("encode shutdown");
    assert_eq!(encoded, r#"{"type":"shutdown"}"#);
    assert_eq!(
        decode_request(&encoded).expect("decode shutdown"),
        Request::Shutdown
    );
    assert_eq!(
        roundtrip_line(&Line::Shutdown),
        Line::Shutdown,
        "shutdown ack must roundtrip"
    );
}

#[test]
fn proto_control_requests_and_lines_roundtrip() {
    let reqs = vec![
        Request::Steer {
            session_id: "s1".to_owned(),
            text: "focus".to_owned(),
        },
        Request::Queue {
            session_id: "s1".to_owned(),
            text: "later".to_owned(),
        },
        Request::Stop {
            session_id: "s1".to_owned(),
        },
        Request::List,
        Request::Show {
            session_id: "s1".to_owned(),
        },
    ];
    for req in reqs {
        let encoded = encode_request(&req).expect("encode request");
        assert_eq!(decode_request(&encoded).expect("decode request"), req);
    }
    let encoded = encode_request(&Request::Steer {
        session_id: "s1".to_owned(),
        text: "x".to_owned(),
    })
    .unwrap();
    assert!(encoded.contains("\"type\":\"steer\""), "{encoded}");
    let encoded = encode_request(&Request::List).unwrap();
    assert_eq!(encoded, r#"{"type":"list"}"#);
    let session = SessionLine {
        id: "s1".to_owned(),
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
    };
    for line in [
        Line::Ack {
            action: "steered".to_owned(),
            session_id: "s1".to_owned(),
        },
        Line::Sessions {
            sessions: vec![session.clone()],
        },
        Line::Session { session },
    ] {
        assert_eq!(roundtrip_line(&line), line);
    }
}

#[test]
fn proto_rejects_unknown_type() {
    let err = decode_line(r#"{"type":"bogus","session_id":"s"}"#).expect_err("unknown type");
    assert!(
        err.0.contains("bogus") || err.0.contains("unknown"),
        "{err}"
    );
    let err_req = decode_request(r#"{"type":"bogus"}"#).expect_err("unknown request");
    assert!(
        err_req.0.contains("bogus") || err_req.0.contains("unknown"),
        "{err_req}"
    );
}

#[test]
fn proto_version_constant_non_empty() {
    assert!(!VERSION.is_empty(), "crate version must be set");
    assert!(VERSION.chars().any(|c| c.is_ascii_digit()), "{VERSION}");
}

#[test]
fn proto_host_tool_requests_roundtrip() {
    let call = Request::HostToolCall {
        token: "tok".to_owned(),
        session_id: "sid".to_owned(),
        tool: "peer_prompt".to_owned(),
        input: json!({"task": "t", "peer": "agy"}),
    };
    let encoded = encode_request(&call).expect("encode");
    assert!(encoded.contains("\"type\":\"host_tool_call\""), "{encoded}");
    assert_eq!(decode_request(&encoded).expect("decode"), call);
    let tools = Request::HostTools {
        token: "tok".to_owned(),
    };
    let encoded = encode_request(&tools).expect("encode");
    assert_eq!(decode_request(&encoded).expect("decode"), tools);
}

#[test]
fn proto_host_tool_lines_roundtrip() {
    let ack = Line::HostToolAck {
        session_id: "sid".to_owned(),
        tool: "peer_prompt".to_owned(),
        body: "{\"job_id\":\"j1\"}".to_owned(),
    };
    assert_eq!(roundtrip_line(&ack), ack);
    let tools = Line::HostTools {
        tools: vec![json!({"name": "peer_prompt"})],
    };
    assert_eq!(roundtrip_line(&tools), tools);
}
