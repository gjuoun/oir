use super::*;
use crate::kernel::mcp::tests::http::{http_config, start_http_mcp_mock};
use crate::kernel::mcp::{McpToolDef, Supervisor};

#[tokio::test]
async fn mcp_dispatch_calls_http_fixture() {
    let dir = temp_dir("mcp-http");
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let sup = Arc::new(Supervisor::connect(&[http_config("echo", url)], &dir).await);
    let out =
        execute_mcp_tool_use("t1", "mcp__echo__echo", &json!({"msg": "hi"}), Some(&sup)).await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(out.name, "mcp__echo__echo");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
}

#[tokio::test]
async fn mcp_dispatch_unknown_lists_catalog() {
    let dir = temp_dir("mcp-unknown");
    let catalog = vec![McpToolDef {
        server: "echo".to_owned(),
        name: "echo".to_owned(),
        description: "Echo".to_owned(),
        input_schema: json!({"type": "object"}),
    }];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let out = execute_mcp_tool_use("t3", "mcp__nope__x", &json!({}), Some(&sup)).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("mcp__echo__echo"), "{}", out.content);

    let out = execute_mcp_tool_use("t4", "mcp__echo__echo", &json!({}), None).await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    let _ = dir;
}

#[tokio::test]
async fn mcp_resources_dispatch_tools() {
    let dir = temp_dir("mcp-resources-dispatch");
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let sup = Arc::new(Supervisor::connect(&[http_config("echo", url)], &dir).await);

    let list = execute_mcp_tool_use("r1", "list_mcp_resources", &json!({}), Some(&sup)).await;
    assert!(!list.is_error, "{list:?}");
    assert!(list.content.contains("echo://note"), "{}", list.content);

    let read = execute_mcp_tool_use(
        "r2",
        "read_mcp_resource",
        &json!({"server": "echo", "uri": "echo://note"}),
        Some(&sup),
    )
    .await;
    assert!(!read.is_error, "{read:?}");
    assert!(read.content.contains("fixture-note"), "{}", read.content);

    let unknown = execute_mcp_tool_use(
        "r3",
        "read_mcp_resource",
        &json!({"server": "nope", "uri": "x://y"}),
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
        Some(&sup),
    )
    .await;
    assert!(missing.is_error, "{missing:?}");
    assert!(missing.content.contains("requires"), "{}", missing.content);
}
