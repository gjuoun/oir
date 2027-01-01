use super::*;
use crate::kernel::turn::compact::{request_bytes, request_bytes_calls};
use std::hint::black_box;
use std::time::Instant;
fn probe_request() -> Request {
    let mut messages = Vec::with_capacity(200);
    for i in 0..200 {
        if i % 3 == 1 {
            messages.push(json!({
                "role":"assistant",
                "content":[
                    {
                        "type":"tool_use", "id":format!("call_{i}"), "name":"read",
                        "input":{"path":format!("apps/oir/src/kernel/turn/file_{i}.rs")}
                    }
                ]
            }));
        } else if i % 3 == 2 {
            messages.push(json!({
                "role":"user",
                "content":[
                    {
                        "type":"tool_result", "tool_use_id":format!("call_{}",i - 1),
                        "content":"x" .repeat(400), "is_error":false
                    }
                ]
            }));
        } else {
            messages
                .push(json!({"role":"user","content":[{"type":"text","text":"y" .repeat(300)}]}));
        }
    }
    let tools: Vec<ToolDef> = (0..20)
        .map(|i| {
            let mut props = serde_json::Map::new();
            for j in 0..8 {
                props.insert(
                    format!("field_{j}"),
                    json!({"type": "string", "description":
    "z".repeat(40)}),
                );
            }
            ToolDef::new(
                format!("tool_{i}"),
                "w".repeat(120),
                json!({"type":
    "object", "properties": props}),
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
#[tokio::test]
async fn request_bytes_skipped_on_success_step() {
    let mut fx = fixture("perf-success");
    let (base, _bodies, server) = text_mock("ok");
    let cancel = CancellationToken::new();
    let before = request_bytes_calls();
    let outcome = run_turn_ok(&mut fx, "hello", &base, &params(), &cancel).await;
    server.abort();
    assert_stop(&outcome, "end_turn");
    assert_eq!(request_bytes_calls() - before, 0);
}
#[tokio::test]
async fn request_bytes_computed_on_overflow_step() {
    let mut fx = fixture("perf-overflow");
    let summary = text_sse("OVERFLOW-SUMMARY");
    let final_text = text_sse("done after overflow");
    let (base, _bodies, server) = seq_mock(vec![
        payload_too_large(),
        sse_resp(&summary),
        sse_resp(&final_text),
    ]);
    let cancel = CancellationToken::new();
    let before = request_bytes_calls();
    let outcome = run_turn_ok(&mut fx, "hello", &base, &params(), &cancel).await;
    server.abort();
    assert_stop(&outcome, "end_turn");
    assert_eq!(request_bytes_calls() - before, 1);
}
