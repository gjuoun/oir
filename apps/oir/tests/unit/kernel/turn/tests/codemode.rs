use super::*;
#[tokio::test]
async fn turn_codemode_tool_invokes_script() {
    let mut fx = fixture("codemode");
    std::fs::write(fx.dir.join("seed.txt"), "hello from codemode\n").expect("seed file");
    let args = r#"{"code":"return await tools.read({ path: \"seed.txt\" });"}"#;
    let (base, bodies, server) =
        seq_mock(vec![tc("call_cm", "codemode", args), tr("done codemode")]);
    let cancel = CancellationToken::new();
    let (res, texts) = run_turn_text(&mut fx, "read seed.txt via codemode", base, &cancel).await;
    ok(&server, res, 2);
    assert_eq!(texts.concat(), "done codemode");
    let seen = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    has(&seen[1], "hello from codemode");
    drop(seen);
    let __a = kinds(&fx.store, &fx.sid);
    assert_eq!(__a, ["user", "assistant", "tool_result", "assistant"]);
    let events = events_of(&fx);
    let payload = parse_json(&events[2].payload);
    assert_eq!(payload["tool_use_id"], "call_cm");
    assert_eq!(payload["name"], "codemode");
    assert_eq!(payload["is_error"], false);
    let __a0 = "hello from codemode";
    has(payload["content"].as_str().unwrap_or_default(), __a0);
}
#[tokio::test]
async fn turn_codemode_inner_write_executes() {
    let mut fx = fixture("codemode-ro");
    let args = r#"{"code":"try { await tools.write({ path: \"blocked.txt\", content: \"x\" }); return \"wrote\"; } catch (e) { return String(e && e.message || e); }"}"#;
    let (base, _bodies, server) = seq_mock(vec![
        tc("call_cm", "codemode", args),
        tr("understood, read-only"),
    ]);
    let cancel = CancellationToken::new();
    let (res, _texts) =
        run_turn_text(&mut fx, "write blocked.txt via codemode", base, &cancel).await;
    ok(&server, res, 2);
    assert!(fx.dir.join("blocked.txt").exists());
    let events = events_of(&fx);
    let payload = parse_json(&events[2].payload);
    assert_eq!(payload["name"], "codemode");
    assert_eq!(payload["is_error"], false);
    let content = payload["content"].as_str().unwrap_or_default();
    has(content, "wrote");
}
#[tokio::test]
async fn turn_codemode_output_over_cap_spills() {
    let mut fx = fixture("codemode-spill");
    let args = r#"{"code":"return \"x\".repeat(60000);"}"#;
    let (base, _bodies, server) = seq_mock(vec![tc("call_cm", "codemode", args), tr("ok")]);
    let cancel = CancellationToken::new();
    let (res, _texts) = run_turn_text(&mut fx, "log 60000 bytes via codemode", base, &cancel).await;
    ok(&server, res, 2);
    let events = events_of(&fx);
    let payload = parse_json(&events[2].payload);
    assert_eq!(payload["name"], "codemode");
    assert_eq!(payload["is_error"], false);
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(content.len() < crate::tools::MAX_OUTPUT);
    assert!(
        content.contains("too long to show whole")
            && content.contains("The full output is saved at")
    );
}
#[tokio::test]
#[ignore = "live acme gateway; requires configured acme provider and network"]
async fn live_acme_codemode() {
    let mut fx = fixture("live-codemode");
    std::fs::write(fx.dir.join("seed.txt"), "hello from live codemode\n").expect("seed file");
    let cancel = CancellationToken::new();
    let live_params = TurnParams {
        max_tokens: 2000,
        ..params()
    };
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(180),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some("Call the codemode tool exactly once; set its code field to a script body that runs \u{60}return await tools.read({ path: \"seed.txt\" });\u{60} and nothing else; then reply with the file contents."),
                &live_params,
                &tool_ctx(&fx.dir),
                &StreamOptions::default(),
                &cancel,
            ),
            &mut |t: &str| texts.push(t.to_owned()),
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("live turn finished within timeout")
    .expect("live turn ok");
    assert!(outcome.steps >= 2);
    let events = events_of(&fx);
    let codemode_result = events
        .iter()
        .filter(|e| e.kind == kind::TOOL_RESULT)
        .find_map(|e| -> Option<serde_json::Value> {
            let payload: serde_json::Value = serde_json::from_str(&e.payload).ok()?;
            (payload["name"] == "codemode" && payload["is_error"] == false).then_some(payload)
        })
        .expect("a non-error codemode tool_result in the event path");
    let content = codemode_result["content"].as_str().unwrap_or_default();
    has(content, "hello from live codemode");
    println!("live_acme_codemode PASS content_contains=hello_from_live_codemode");
}
