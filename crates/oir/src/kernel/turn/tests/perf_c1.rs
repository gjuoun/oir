use super::*;
use crate::kernel::turn::compact::{request_bytes, request_bytes_calls};
use std::hint::black_box;
use std::time::Instant;

fn probe_request() -> Request {
    let mut messages = Vec::with_capacity(200);
    for i in 0..200 {
        if i % 3 == 1 {
            messages.push(json!({
                "role": "assistant",
                "content": [{
                    "type": "tool_use",
                    "id": format!("call_{i}"),
                    "name": "read",
                    "input": {"path": format!("crates/oir/src/kernel/turn/file_{i}.rs")}
                }]
            }));
        } else if i % 3 == 2 {
            messages.push(json!({
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": format!("call_{}", i - 1),
                    "content": "x".repeat(400),
                    "is_error": false
                }]
            }));
        } else {
            messages.push(json!({
                "role": "user",
                "content": [{"type": "text", "text": "y".repeat(300)}]
            }));
        }
    }
    let tools: Vec<ToolDef> = (0..20)
        .map(|i| {
            let mut props = serde_json::Map::new();
            for j in 0..8 {
                props.insert(
                    format!("field_{j}"),
                    json!({"type": "string", "description": "z".repeat(40)}),
                );
            }
            ToolDef::new(
                format!("tool_{i}"),
                "w".repeat(120),
                json!({"type": "object", "properties": props}),
            )
        })
        .collect();
    Request {
        model: "group/flash".to_owned(),
        system: Some(Arc::from("s".repeat(1200))),
        messages: Value::Array(messages),
        tools: Arc::new(tools),
        max_tokens: 4096,
    }
}

#[test]
#[ignore = "perf probe; run with --ignored --nocapture"]
fn perf_c1_request_bytes_probe() {
    let req = probe_request();
    let n = 500usize;
    let t = Instant::now();
    let mut acc = 0usize;
    for _ in 0..n {
        acc += black_box(request_bytes(black_box(&req)));
    }
    let per = t.elapsed().as_nanos() / n as u128;
    println!("request_bytes: {per} ns/call (acc={acc})");
}

/// C-1 / D1: a successful step must not compute request_bytes at all.
#[tokio::test]
async fn request_bytes_skipped_on_success_step() {
    let mut fx = fixture("perf-success");
    let body = text_sse("ok");
    let (base, _bodies, server) =
        start_mock(move |_| http_response("200 OK", "content-type: text/event-stream\r\n", &body));
    let cancel = CancellationToken::new();
    let before = request_bytes_calls();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &params(10),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("end_turn"),
        "{outcome:?}"
    );
    assert_eq!(
        request_bytes_calls() - before,
        0,
        "success path must not compute request_bytes"
    );
}

/// C-1 / D1: the overflow branch still computes request_bytes (once).
#[tokio::test]
async fn request_bytes_computed_on_overflow_step() {
    let mut fx = fixture("perf-overflow");
    let summary = text_sse("OVERFLOW-SUMMARY");
    let final_text = text_sse("done after overflow");
    let (base, _bodies, server) = start_mock(move |n| match n {
        1 => http_response(
            "413 Payload Too Large",
            "content-type: application/json\r\n",
            r#"{"error":{"message":"context length exceeded"}}"#,
        ),
        2 => http_response("200 OK", "content-type: text/event-stream\r\n", &summary),
        _ => http_response("200 OK", "content-type: text/event-stream\r\n", &final_text),
    });
    let cancel = CancellationToken::new();
    let before = request_bytes_calls();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &params(10),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("end_turn"),
        "{outcome:?}"
    );
    assert_eq!(
        request_bytes_calls() - before,
        1,
        "overflow branch computes request_bytes once"
    );
}
