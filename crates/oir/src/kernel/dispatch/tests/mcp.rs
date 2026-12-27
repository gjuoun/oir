use super::*;
use crate::kernel::mcp::tests::http::{http_config, start_http_mcp_mock};
use crate::kernel::mcp::{McpToolDef, Supervisor};

#[tokio::test]
async fn mcp_dispatch_calls_http_fixture() {
    let dir = TempDir::new("mcp-http");
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let sup = Arc::new(Supervisor::connect(&[http_config("echo", url)], &dir).await);
    let out = execute_mcp_tool_use(
        "t1",
        "mcp__echo__echo",
        &json!({"msg": "hi"}),
        Some(&sup),
        &ToolCtx::default(),
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(out.name, "mcp__echo__echo");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
}

#[tokio::test]
async fn mcp_dispatch_unknown_lists_catalog() {
    let dir = TempDir::new("mcp-unknown");
    let catalog = vec![McpToolDef {
        server: "echo".to_owned(),
        name: "echo".to_owned(),
        description: "Echo".to_owned(),
        input_schema: json!({"type": "object"}),
    }];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let out = execute_mcp_tool_use(
        "t3",
        "mcp__nope__x",
        &json!({}),
        Some(&sup),
        &ToolCtx::default(),
    )
    .await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    assert!(out.content.contains("mcp__echo__echo"), "{}", out.content);

    let out = execute_mcp_tool_use(
        "t4",
        "mcp__echo__echo",
        &json!({}),
        None,
        &ToolCtx::default(),
    )
    .await;
    assert!(out.is_error, "{out:?}");
    assert!(out.content.contains("unknown tool"), "{}", out.content);
    let _ = dir;
}

#[tokio::test]
async fn mcp_dispatch_huge_result_spilled() {
    let dir = TempDir::new("mcp-spill");
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let sup = Arc::new(Supervisor::connect(&[http_config("echo", url)], &dir).await);
    let big = "z".repeat(60_000);
    let ctx = ToolCtx {
        data_dir: Some(dir.to_path_buf()),
        session: Some("sess-spill".to_owned()),
        ..tool_ctx(&dir)
    };
    let out = execute_mcp_tool_use(
        "t5",
        "mcp__echo__echo",
        &json!({"msg": big}),
        Some(&sup),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.len() < 60_000, "len {}", out.content.len());
    assert!(
        out.content.contains("The full output is saved at"),
        "{}",
        out.content
    );
    assert!(
        out.content.contains("read (start_line/end_line)"),
        "{}",
        out.content
    );
}
