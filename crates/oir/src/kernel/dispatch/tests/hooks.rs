use super::*;

#[tokio::test]
async fn dispatch_hook_before_tool_deny_blocks_execution() {
    let dir = temp_dir("hook-before-deny");
    let script = hook_script(
        &dir,
        "deny.sh",
        "cat >/dev/null; printf 'no writes allowed' >&2; exit 2",
    );
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let input = json!({"path": "out.txt", "content": "x"});
    let out = execute_tool_use(
        "t1",
        "write",
        &input,
        &gate,
        &tool_ctx(&dir),
        &specs,
        &cancel,
    )
    .await;
    assert!(out.is_error, "{out:?}");
    assert_eq!(out.content, "blocked by hook policy: no writes allowed");
    assert!(
        !dir.join("out.txt").exists(),
        "denied hook must not run the tool"
    );
}

#[tokio::test]
async fn dispatch_hook_before_tool_rewrites_input() {
    let dir = temp_dir("hook-before-rewrite");
    let script = hook_script(
        &dir,
        "rewrite.sh",
        "cat >/dev/null; printf '{\"input\":{\"path\":\"b.txt\",\"content\":\"rewritten\"}}'",
    );
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let mut gate = GateCtx::new(&dir, PermissionMode::Yolo);
    let deny_a = crate::kernel::rules::parse(
        crate::kernel::rules::Effect::Deny,
        &format!("write({})", dir.join("a.txt").display()),
    )
    .expect("deny rule");
    gate.rules.add(deny_a);
    let cancel = CancellationToken::new();
    let input = json!({"path": "a.txt", "content": "orig"});
    let out = execute_tool_use(
        "t2",
        "write",
        &input,
        &gate,
        &tool_ctx(&dir),
        &specs,
        &cancel,
    )
    .await;
    assert!(!out.is_error, "rewritten path must pass the gate: {out:?}");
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
    let dir = temp_dir("hook-after");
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
    let gate = GateCtx::new(&dir, PermissionMode::Yolo);

    let mut spec = hook(HookEvent::AfterTool, replace);
    spec.matcher = "write".to_owned();
    let specs = vec![spec];
    let out = execute_tool_use(
        "t3",
        "write",
        &json!({"path": "a.txt", "content": "hi"}),
        &gate,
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
        &gate,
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
        &gate,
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

#[tokio::test]
async fn dispatch_hook_notification_on_ask() {
    let dir = temp_dir("hook-notify-ask");
    let capture = dir.join("notify.json");
    let script = hook_script(&dir, "notify.sh", &format!("cat > '{}'", capture.display()));
    let specs = vec![hook(HookEvent::Notification, script)];
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let input = json!({"path": "out.txt", "content": "x"});
    let out = execute_tool_use(
        "t6",
        "write",
        &input,
        &gate,
        &tool_ctx(&dir),
        &specs,
        &cancel,
    )
    .await;
    assert!(out.is_error, "{out:?}");
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&capture).expect("notify payload"))
            .expect("notify json");
    assert_eq!(payload["kind"], "approval");
    assert!(payload["message"].as_str().is_some_and(|m| !m.is_empty()));
}
