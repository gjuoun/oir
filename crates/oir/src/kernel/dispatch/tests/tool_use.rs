use super::*;

#[tokio::test]
async fn dispatch_allows_read_tool() {
    let dir = TempDir::new("allows-read");
    std::fs::write(
        dir.join("a.txt"),
        "hello dispatch
",
    )
    .expect("seed file");
    let input = json!({ "path": "a.txt" });
    let cancel = CancellationToken::new();
    let out = execute_tool_use("t1", "read", &input, &tool_ctx(&dir), &[], &cancel).await;
    assert!(!out.is_error, "read payload: {out:?}");
    assert_eq!(out.tool_use_id, "t1");
    assert_eq!(out.name, "read");
    assert!(out.content.contains("hello dispatch"), "{}", out.content);
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    assert_eq!(payload["tool_use_id"], "t1");
    assert_eq!(payload["is_error"], false);
}

#[tokio::test]
async fn dispatch_write_executes_without_gate() {
    let dir = TempDir::new("ask-denies-write");
    let input = json!({ "path": "out.txt", "content": "x" });
    let cancel = CancellationToken::new();
    let out = execute_tool_use("t2", "write", &input, &tool_ctx(&dir), &[], &cancel).await;
    assert!(!out.is_error, "no permission gate (OIR-90): {out:?}");
    assert_eq!(
        std::fs::read_to_string(dir.join("out.txt")).expect("out.txt"),
        "x"
    );
}

#[tokio::test]
async fn dispatch_unknown_tool_errors() {
    let dir = TempDir::new("unknown-tool");
    let cancel = CancellationToken::new();
    let out = execute_tool_use("t3", "nope_tool", &json!({}), &tool_ctx(&dir), &[], &cancel).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("read"), "{}", out.content);
}
