use super::*;

fn prefix_request_json(request: &str) -> serde_json::Value {
    let body = request
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or(request)
        .trim_start();
    serde_json::from_str(body).expect("request json")
}

fn prefix_system_text(body: &serde_json::Value) -> String {
    body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| matches!(m["role"].as_str(), Some("system" | "developer")))
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .expect("system message")
}

fn prefix_declared_tool_names(body: &serde_json::Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["function"]["name"].as_str())
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn compact_prefix_cached_request_reuses_loop_system_and_tools() {
    let mut fx = fixture("compact-prefix");
    fx.store
        .append(
            &fx.sid,
            kind::USER,
            &agent::user_payload("start the task"),
            AppendOptions::default(),
        )
        .expect("seed user");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"tool_use","id":"old_call","name":"read","input":{"path":"seed.txt"}}]}"#,
            AppendOptions::default(),
        )
        .expect("seed assistant");
    let large_payload = json!({
        "tool_use_id": "old_call",
        "name": "read",
        "content": "LARGE-TOOL-RESULT-MARKER ".repeat(400),
        "is_error": false,
    })
    .to_string();
    fx.store
        .append(
            &fx.sid,
            kind::TOOL_RESULT,
            &large_payload,
            AppendOptions::default(),
        )
        .expect("seed tool result");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"done earlier"}],"stop_reason":"end_turn"}"#,
            AppendOptions::default(),
        )
        .expect("seed final assistant");

    let summary = text_sse("SUMMARY-OF-HISTORY");
    let final_text = text_sse("final after compaction");
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => http_response("200 OK", "content-type: text/event-stream\r\n", &summary),
        _ => http_response("200 OK", "content-type: text/event-stream\r\n", &final_text),
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let p = TurnParams {
        context_window: 1024,
        max_tokens: 0,
        ..params(10)
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "continue",
            &p,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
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

    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 2, "compaction request then loop request");
    assert!(
        requests[0].contains("Summarize this conversation so far"),
        "request 1 is the cached compaction request: {}",
        requests[0]
    );
    let compaction_body = prefix_request_json(&requests[0]);
    let loop_body = prefix_request_json(&requests[1]);
    let compaction_system = prefix_system_text(&compaction_body);
    let loop_system = prefix_system_text(&loop_body);
    assert!(
        loop_system.contains("<codemode>"),
        "loop system carries codemode section: {loop_system}"
    );
    assert_eq!(
        compaction_system, loop_system,
        "cached compaction system equals loop system"
    );
    assert_eq!(prefix_declared_tool_names(&compaction_body), ["codemode"]);
    assert_eq!(prefix_declared_tool_names(&loop_body), ["codemode"]);
}
