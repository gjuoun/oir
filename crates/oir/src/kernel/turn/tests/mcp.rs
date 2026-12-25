use super::*;

#[test]
fn mcp_dispatch_tool_defs_include_catalog() {
    let catalog = vec![McpToolDef {
        server: "echo".to_owned(),
        name: "echo".to_owned(),
        description: "Echo a message back".to_owned(),
        input_schema: json!({"type": "object"}),
    }];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None);
    setup.mcp = Some(sup.clone());
    let names: Vec<String> = tool_defs_for(&setup).into_iter().map(|d| d.name).collect();
    assert_eq!(
        names.last().map(String::as_str),
        Some("mcp__echo__echo"),
        "{names:?}"
    );
    // Worker child has no MCP supervisor (mcp: None): no catalog/resource tools.
    let child = TurnSetup::worker(
        None,
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
    );
    assert!(child.mcp.is_none());
    let child_names: Vec<String> = tool_defs_for(&child).into_iter().map(|d| d.name).collect();
    assert_eq!(
        child_names,
        ["read", "write", "edit", "bash", "process", "codemode"]
    );
    assert!(!child_names.iter().any(|n| n.starts_with("mcp")));
    assert!(!child_names.iter().any(|n| n.contains("mcp_resource")));
}

#[tokio::test]
async fn mcp_dispatch_turn_loop_calls_stdio_fixture() {
    let mut fx = fixture("mcp-turn");
    let script = fx.dir.join("mcp_echo.py");
    std::fs::write(&script, crate::kernel::mcp::tests::FIXTURE_PY).expect("write fixture");
    let cfg = McpServerConfig {
        name: "echo".to_owned(),
        transport: McpTransport::Stdio {
            command: "python3".to_owned(),
            args: vec![script.display().to_string()],
            env: vec![],
        },
    };
    let sup = Arc::new(Supervisor::connect(&[cfg], &fx.dir).await);
    let args = serde_json::to_string(&json!({"msg": "hi"})).unwrap();
    let first = tool_call_sse("call_mcp", "mcp__echo__echo", &args);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("mcp done"),
            )
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "echo hi",
            &params(10),
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            Some(sup),
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2, "two model requests");
    assert!(
        seen[0].contains("mcp__echo__echo"),
        "tools include MCP tool: {}",
        seen[0]
    );
    assert!(
        seen[0].contains("list_mcp_resources") && seen[0].contains("read_mcp_resource"),
        "resource tools advertised with a connected server: {}",
        seen[0]
    );
    assert!(
        seen[1].contains("echo: hi"),
        "tool result reaches model: {}",
        seen[1]
    );
}
