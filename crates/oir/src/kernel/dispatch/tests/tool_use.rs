use super::*;

#[tokio::test]
async fn dispatch_allows_read_tool() {
    let dir = temp_dir("allows-read");
    std::fs::write(
        dir.join("a.txt"),
        "hello dispatch
",
    )
    .expect("seed file");
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let input = json!({ "path": "a.txt" });
    let cancel = CancellationToken::new();
    let out = execute_tool_use("t1", "read", &input, &gate, &tool_ctx(&dir), &[], &cancel).await;
    assert!(!out.is_error, "read payload: {out:?}");
    assert_eq!(out.tool_use_id, "t1");
    assert_eq!(out.name, "read");
    assert!(out.content.contains("hello dispatch"), "{}", out.content);
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    assert_eq!(payload["tool_use_id"], "t1");
    assert_eq!(payload["is_error"], false);
}

#[tokio::test]
async fn dispatch_ask_mode_denies_write() {
    let dir = temp_dir("ask-denies-write");
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let input = json!({ "path": "out.txt", "content": "x" });
    let cancel = CancellationToken::new();
    let out = execute_tool_use("t2", "write", &input, &gate, &tool_ctx(&dir), &[], &cancel).await;
    assert!(out.is_error, "ask must deny headless: {out:?}");
    assert!(
        out.content.contains("ask") || out.content.contains("blocked"),
        "{}",
        out.content
    );
    assert!(!dir.join("out.txt").exists(), "file must not be created");
}

#[tokio::test]
async fn dispatch_agent_gate_meta_allow() {
    let dir = temp_dir("agent-meta");
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let verdict = crate::kernel::gate::check(
        &gate,
        crate::kernel::types::ToolClass::Meta,
        "agent",
        &json!({"task": "x"}),
    );
    assert_eq!(verdict.decision, Decision::Allow, "{verdict:?}");
}

#[tokio::test]
async fn dispatch_unknown_tool_errors() {
    let dir = temp_dir("unknown-tool");
    let gate = GateCtx::new(&dir, PermissionMode::Yolo);
    let cancel = CancellationToken::new();
    let out = execute_tool_use(
        "t3",
        "nope_tool",
        &json!({}),
        &gate,
        &tool_ctx(&dir),
        &[],
        &cancel,
    )
    .await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("read"), "{}", out.content);
}
