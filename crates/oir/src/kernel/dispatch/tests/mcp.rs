use super::*;

#[tokio::test]
async fn mcp_dispatch_yolo_calls_stdio_fixture() {
    let dir = temp_dir("mcp-yolo");
    let cfg = mcp_echo_config(&dir, vec![]);
    let sup = Arc::new(Supervisor::connect(&[cfg], &dir).await);
    let gate = GateCtx::new(&dir, PermissionMode::Yolo);
    let out = execute_mcp_tool_use(
        "t1",
        "mcp__echo__echo",
        &json!({"msg": "hi"}),
        &gate,
        Some(&sup),
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(out.name, "mcp__echo__echo");
    assert!(out.content.contains("echo: hi"), "{}", out.content);
}

#[tokio::test]
async fn mcp_dispatch_ask_blocks_without_call() {
    let dir = temp_dir("mcp-ask");
    let log = dir.join("calls.log");
    let cfg = mcp_echo_config(
        &dir,
        vec![("ECHO_CALL_LOG".to_owned(), log.display().to_string())],
    );
    let sup = Arc::new(Supervisor::connect(&[cfg], &dir).await);
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let out = execute_mcp_tool_use(
        "t2",
        "mcp__echo__echo",
        &json!({"msg": "hi"}),
        &gate,
        Some(&sup),
    )
    .await;
    assert!(out.is_error, "{out:?}");
    assert!(
        out.content.contains("blocked by the permission gate"),
        "{}",
        out.content
    );
    assert!(out.content.contains("mcp__echo__echo"), "{}", out.content);
    assert!(!log.exists(), "fixture must not be called when blocked");
}

#[tokio::test]
async fn mcp_dispatch_unknown_lists_catalog() {
    let dir = temp_dir("mcp-unknown");
    let cfg = mcp_echo_config(&dir, vec![]);
    let sup = Arc::new(Supervisor::connect(&[cfg], &dir).await);
    let gate = GateCtx::new(&dir, PermissionMode::Yolo);
    let out = execute_mcp_tool_use("t3", "mcp__nope__x", &json!({}), &gate, Some(&sup)).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("mcp__echo__echo"), "{}", out.content);

    let out = execute_mcp_tool_use("t4", "mcp__echo__echo", &json!({}), &gate, None).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
}

#[tokio::test]
async fn mcp_resources_dispatch_tools() {
    let dir = temp_dir("mcp-resources-dispatch");
    let cfg = mcp_echo_config(&dir, vec![]);
    let sup = Arc::new(Supervisor::connect(&[cfg], &dir).await);
    let gate = GateCtx::new(&dir, PermissionMode::Ask);

    let list =
        execute_mcp_tool_use("r1", "list_mcp_resources", &json!({}), &gate, Some(&sup)).await;
    assert!(!list.is_error, "{list:?}");
    assert!(list.content.contains("echo://note"), "{}", list.content);

    let read = execute_mcp_tool_use(
        "r2",
        "read_mcp_resource",
        &json!({"server": "echo", "uri": "echo://note"}),
        &gate,
        Some(&sup),
    )
    .await;
    assert!(!read.is_error, "{read:?}");
    assert!(read.content.contains("fixture-note"), "{}", read.content);

    let unknown = execute_mcp_tool_use(
        "r3",
        "read_mcp_resource",
        &json!({"server": "nope", "uri": "x://y"}),
        &gate,
        Some(&sup),
    )
    .await;
    assert!(unknown.is_error, "{unknown:?}");
    assert!(unknown.content.contains("nope"), "{}", unknown.content);
    assert!(
        unknown.content.contains("unknown MCP server"),
        "{}",
        unknown.content
    );

    let missing = execute_mcp_tool_use(
        "r4",
        "read_mcp_resource",
        &json!({"server": "echo"}),
        &gate,
        Some(&sup),
    )
    .await;
    assert!(missing.is_error, "{missing:?}");
    assert!(missing.content.contains("requires"), "{}", missing.content);
}
