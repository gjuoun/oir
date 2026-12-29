use super::*;

#[tokio::test]
async fn turn_codemode_tool_invokes_script() {
    let mut fx = fixture("codemode");
    std::fs::write(fx.dir.join("seed.txt"), "hello from codemode\n").expect("seed file");
    let args = r#"{"code":"return await tools.read({ path: \"seed.txt\" });"}"#;
    let first = tool_call_sse("call_cm", "codemode", args);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done codemode"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "read seed.txt via codemode",
            &params(),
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
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(texts.concat(), "done codemode", "{texts:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2, "two model requests");
    assert!(
        seen[1].contains("hello from codemode"),
        "2nd request carries tool result: {}",
        seen[1]
    );
    drop(seen);
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        ["user", "assistant", "tool_result", "assistant"]
    );
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let payload: serde_json::Value =
        serde_json::from_str(&events[2].payload).expect("tool_result payload");
    assert_eq!(payload["tool_use_id"], "call_cm", "{payload}");
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("hello from codemode"),
        "content carries the read result: {payload}"
    );
}

#[tokio::test]
async fn turn_codemode_inner_write_executes() {
    let mut fx = fixture("codemode-ro");
    let args = r#"{"code":"try { await tools.write({ path: \"blocked.txt\", content: \"x\" }); return \"wrote\"; } catch (e) { return String(e && e.message || e); }"}"#;
    let first = tool_call_sse("call_cm", "codemode", args);
    let (base, _bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("understood, read-only"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "write blocked.txt via codemode",
            &params(),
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
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert!(
        fx.dir.join("blocked.txt").exists(),
        "inner write lands with no permission gate (OIR-90)"
    );
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let payload: serde_json::Value =
        serde_json::from_str(&events[2].payload).expect("tool_result payload");
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(content.contains("wrote"), "inner write reported: {content}");
}

#[tokio::test]
async fn turn_codemode_output_over_cap_spills() {
    let mut fx = fixture("codemode-spill");
    let args = r#"{"code":"return \"x\".repeat(60000);"}"#;
    let first = tool_call_sse("call_cm", "codemode", args);
    let (base, _bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("ok"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "log 60000 bytes via codemode",
            &params(),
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
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let payload: serde_json::Value =
        serde_json::from_str(&events[2].payload).expect("tool_result payload");
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.len() < crate::tools::MAX_OUTPUT,
        "outer codemode result must spill, got {} bytes",
        content.len()
    );
    assert!(
        content.contains("too long to show whole")
            && content.contains("The full output is saved at"),
        "spill preview note present: {content}"
    );
}

/// Live acme gateway check for the codemode tool. Ignored by default;
/// rerun with: cargo test -p oir live_acme_codemode -- --ignored --nocapture
/// Requires a configured acme provider (config.json) and network
/// reachability to the acme gateway. Never prints the credential.
#[tokio::test]
#[ignore = "live acme gateway; requires configured acme provider and network"]
async fn live_acme_codemode() {
    let mut fx = fixture("live-codemode");
    std::fs::write(fx.dir.join("seed.txt"), "hello from live codemode\n").expect("seed file");
    let cancel = CancellationToken::new();
    let live_params = TurnParams {
        model: "group/flash".to_owned(),
        media_read: std::collections::BTreeMap::new(),
        max_tokens: 2000,
        context_window: 0,
        hooks: Arc::new(Vec::new()),
        system_prompt: None,
        append_system_prompt: None,
        system_prebuilt: None,
        steer: SteerQueue::default(),
        model_resolver: None,
        session_run: None,
    };
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(180),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "Call the codemode tool exactly once; set its code field to a script body that runs \u{60}return await tools.read({ path: \"seed.txt\" });\u{60} and nothing else; then reply with the file contents.",
            &live_params,
            &tool_ctx(&fx.dir),
            &StreamOptions::default(),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("live turn finished within timeout")
    .expect("live turn ok");
    assert!(outcome.steps >= 2, "no tool call happened: {outcome:?}");
    let events = fx.store.head_path(&fx.sid).expect("head path");
    let codemode_result = events
        .iter()
        .filter(|e| e.kind == kind::TOOL_RESULT)
        .find_map(|e| -> Option<serde_json::Value> {
            let payload: serde_json::Value = serde_json::from_str(&e.payload).ok()?;
            (payload["name"] == "codemode" && payload["is_error"] == false).then_some(payload)
        })
        .expect("a non-error codemode tool_result in the event path");
    let content = codemode_result["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("hello from live codemode"),
        "codemode result content: {content}"
    );
    println!("live_acme_codemode PASS content_contains=hello_from_live_codemode");
}
