use super::*;
#[tokio::test]
async fn dispatch_allows_read_tool() {
    let dir = TempDir::new("allows-read");
    std::fs::write(dir.join("a.txt"), "hello dispatch\n").expect("seed file");
    let out = exec(&dir, "t1", "read", &json!({"path": "a.txt"})).await;
    assert!(!out.is_error, "read payload: {out:?}");
    assert_eq!(out.tool_use_id, "t1");
    assert_eq!(out.name, "read");
    assert!(out.content.contains("hello dispatch"), "{}", out.content);
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    assert_eq!(payload["tool_use_id"], "t1");
    assert_eq!(payload["is_error"], false);
    let dir = TempDir::new("ask-denies-write");
    let out = exec(
        &dir,
        "t2",
        "write",
        &json!({"path": "out.txt", "content": "x"}),
    )
    .await;
    assert!(!out.is_error, "no permission gate (OIR-90): {out:?}");
    let written = std::fs::read_to_string(dir.join("out.txt")).expect("out.txt");
    assert_eq!(written, "x");
    let dir = TempDir::new("unknown-tool");
    let out = exec(&dir, "t3", "nope_tool", &json!({})).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("read"), "{}", out.content);
}
