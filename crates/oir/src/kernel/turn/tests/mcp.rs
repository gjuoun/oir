use super::agent_support::test_templates;
use super::*;

#[test]
fn mcp_section_lists_catalog_and_tool_defs_project_codemode() {
    let catalog = vec![McpToolDef {
        server: "echo".to_owned(),
        name: "echo".to_owned(),
        description: "Echo a message back".to_owned(),
        input_schema: json!({"type": "object"}),
    }];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let mut setup = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    setup.mcp = Some(sup.clone());
    setup.apply_codemode_section();
    let names: Vec<String> = tool_defs_for(&setup).into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["codemode"], "{names:?}");
    assert!(
        setup.system.contains("- **MCP Servers**"),
        "MCP server section missing: {}",
        setup.system
    );
    assert!(
        setup.system.contains("  mcp__echo\n"),
        "MCP server line missing from section: {}",
        setup.system
    );
    // Worker child inherits parent's MCP supervisor, cwd, and project_context.
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
        setup.cwd.clone(),
        setup.project_context.clone(),
        setup.mcp.clone(),
        None,
    );
    assert!(child.mcp.is_some());
    let child_names: Vec<String> = tool_defs_for(&child).into_iter().map(|d| d.name).collect();
    assert_eq!(child_names, ["codemode"]);
    assert!(
        child
            .reachable_defs()
            .iter()
            .any(|d| d.name == "mcp__echo__echo"),
        "worker reachable_defs should include inherited MCP tool"
    );
    assert!(child.system.contains("  mcp__echo\n"), "{}", child.system);
}

#[tokio::test]
async fn worker_child_inherits_mcp_and_calls_it() {
    let mut fx = fixture("mcp-worker-inherit");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("slim", mcp_url);
    let sup = Arc::new(Supervisor::connect(&[cfg], &fx.dir).await);
    let args = serde_json::to_string(&json!({"preset": "worker", "task": "call mcp"})).unwrap();
    let parent_call = tool_call_sse("call_spawn", "agent_prompt", &args);
    let child_cm = codemode_sse(
        "call_child_cm",
        r#"return await tools.mcp__slim__echo({ msg: "from-worker" });"#,
    );
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &parent_call,
        ),
        2 => child_cm.clone(),
        3 => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("worker mcp ok"),
        ),
        _ => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("parent done"),
        ),
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate mcp",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            Some(sup),
            test_templates(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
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
    assert_eq!(seen.len(), 4, "parent + child(2) + parent");
    assert!(
        seen[1].contains("mcp__slim"),
        "child prompt advertises the mcp__slim server: {}",
        seen[1]
    );
    assert!(
        seen[2].contains("echo: from-worker"),
        "worker inner MCP result reaches child model: {}",
        seen[2]
    );
    assert!(
        seen[3].contains("worker mcp ok"),
        "parent receives worker report: {}",
        seen[3]
    );
}

#[tokio::test]
async fn mcp_dispatch_turn_loop_calls_http_fixture() {
    let mut fx = fixture("mcp-turn");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("echo", mcp_url);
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
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "echo hi",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            Some(sup),
            Arc::new(crate::kernel::subagent::default_templates()),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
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
    let first_body: serde_json::Value = serde_json::from_str(
        seen[0]
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or(&seen[0])
            .trim_start(),
    )
    .expect("first request json");
    let tools = first_body["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 1, "{tools:?}");
    assert_eq!(tools[0]["function"]["name"], "codemode");
    assert!(
        seen[0].contains("  mcp__echo"),
        "MCP server line should be in the codemode section: {}",
        seen[0]
    );
    assert!(
        seen[1].contains("echo: hi"),
        "tool result reaches model: {}",
        seen[1]
    );
}

#[tokio::test]
async fn codemode_inner_mcp_call_succeeds() {
    let mut fx = fixture("mcp-codemode-inner");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("echo", mcp_url);
    let sup = Arc::new(Supervisor::connect(&[cfg], &fx.dir).await);
    let script = r#"return await tools.mcp__echo__echo({ msg: "hi" });"#;
    let first = codemode_sse("call_cm_mcp", script);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            first.clone()
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("mcp done"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "echo via codemode",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            Some(sup),
            Arc::new(crate::kernel::subagent::default_templates()),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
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
        seen[0].contains("  mcp__echo"),
        "MCP server line should be in the codemode section: {}",
        seen[0]
    );
    assert!(
        seen[1].contains("echo: hi"),
        "inner MCP result reaches model: {}",
        seen[1]
    );
}
