use super::*;
#[tokio::test]
async fn hooks_e2e_after_tool_append_visible() {
    let mut fx = fixture("hooks-e2e-after-tool");
    let __a0 = "cat >/dev/null; printf '{\"append\":\"e2e-after-append\"}'";
    let cmd = hook_script(&fx.dir, "after.sh", __a0);
    let mut spec = hook(HookEvent::AfterTool, cmd);
    spec.matcher = "write".to_owned();
    let mut p = params();
    p.hooks = Arc::new(vec![spec]);
    let (base, bodies, server) = sse_mock(vec![
        tool_call_sse(
            "call_1",
            "write",
            r#"{"path":"written.txt","content":"hello"}"#,
        ),
        text_sse("done"),
    ]);
    let cancel = CancellationToken::new();
    let __g0 = run_turn_quiet(&mut fx, "write a file", base, &p, &cancel).await;
    let outcome = __g0.expect("turn timeout").expect("turn ok");
    assert_stop(&outcome, "end_turn");
    assert_eq!(
        std::fs::read_to_string(fx.dir.join("written.txt")).expect("written.txt"),
        "hello"
    );
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 2);
    has(&logged[1], "[after_tool hook]");
    has(&logged[1], "e2e-after-append");
    server.abort();
}
