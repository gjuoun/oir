use super::*;

#[tokio::test]
async fn dispatch_hook_before_tool_deny_blocks_execution() {
    let dir = TempDir::new("hook-before-deny");
    let script = hook_script(
        &dir,
        "deny.sh",
        "cat >/dev/null; printf 'no writes allowed' >&2; exit 2",
    );
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let cancel = CancellationToken::new();
    let input = json!({"path": "out.txt", "content": "x"});
    let out = execute_tool_use("t1", "write", &input, &tool_ctx(&dir), &specs, &cancel).await;
    assert!(out.is_error, "{out:?}");
    assert_eq!(out.content, "blocked by hook policy: no writes allowed");
    assert!(
        !dir.join("out.txt").exists(),
        "denied hook must not run the tool"
    );
}

#[tokio::test]
async fn dispatch_hook_before_tool_rewrites_input() {
    let dir = TempDir::new("hook-before-rewrite");
    let script = hook_script(
        &dir,
        "rewrite.sh",
        "cat >/dev/null; printf '{\"input\":{\"path\":\"b.txt\",\"content\":\"rewritten\"}}'",
    );
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let cancel = CancellationToken::new();
    let input = json!({"path": "a.txt", "content": "orig"});
    let out = execute_tool_use("t2", "write", &input, &tool_ctx(&dir), &specs, &cancel).await;
    assert!(!out.is_error, "rewritten path must execute: {out:?}");
    assert!(
        !dir.join("a.txt").exists(),
        "original path must not be written"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("b.txt")).expect("b.txt"),
        "rewritten"
    );
}

#[tokio::test]
async fn dispatch_hook_after_tool_content_and_append() {
    let dir = TempDir::new("hook-after");
    let replace = hook_script(
        &dir,
        "replace.sh",
        "cat >/dev/null; printf '{\"content\":\"replaced-result\"}'",
    );
    let append = hook_script(
        &dir,
        "append.sh",
        "cat >/dev/null; printf '{\"append\":\"extra-note\"}'",
    );
    let cancel = CancellationToken::new();
    let ctx = tool_ctx(&dir);

    let mut spec = hook(HookEvent::AfterTool, replace);
    spec.matcher = "write".to_owned();
    let specs = vec![spec];
    let out = execute_tool_use(
        "t3",
        "write",
        &json!({"path": "a.txt", "content": "hi"}),
        &ctx,
        &specs,
        &cancel,
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(out.content, "replaced-result");

    let mut spec = hook(HookEvent::AfterTool, append);
    spec.matcher = "write".to_owned();
    let specs = vec![spec];
    let out = execute_tool_use(
        "t4",
        "write",
        &json!({"path": "a.txt", "content": "hi2"}),
        &ctx,
        &specs,
        &cancel,
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    assert!(
        out.content.ends_with("\n[after_tool hook]\nextra-note"),
        "{}",
        out.content
    );

    // The matcher excludes other tools: read result stays untouched.
    let out = execute_tool_use(
        "t5",
        "read",
        &json!({"path": "a.txt"}),
        &ctx,
        &specs,
        &cancel,
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    assert!(
        !out.content.contains("[after_tool hook]"),
        "{}",
        out.content
    );
}
