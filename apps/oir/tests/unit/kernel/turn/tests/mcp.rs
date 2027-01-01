use super::*;
#[test]
fn mcp_section_lists_catalog_and_tool_defs_project_codemode() {
    let sup = Arc::new(Supervisor::with_catalog_for_test(vec![mcp_def(
        "echo",
        "echo",
        "Echo a message back",
    )]));
    let __a0 = Limits::default();
    let mut setup = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    setup.mcp = Some(sup.clone());
    setup.apply_codemode_section();
    let names: Vec<String> = tool_defs_for(&setup).into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["codemode"]);
    has(&setup.system, "- **MCP Servers**");
    has(&setup.system, "  mcp__echo\n");
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &Arc::from(agent::system_prompt());
    let __a4 = setup.cwd.clone();
    let __a5 = setup.project_context.clone();
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, __a4, __a5, setup.mcp.clone(), None);
    assert!(child.mcp.is_some());
    let child_names: Vec<String> = tool_defs_for(&child).into_iter().map(|d| d.name).collect();
    assert_eq!(child_names, ["codemode"]);
    assert!(
        child
            .reachable_defs()
            .iter()
            .any(|d| d.name == "mcp__echo__echo")
    );
    has(&child.system, "  mcp__echo\n");
}
#[tokio::test]
async fn worker_child_inherits_mcp_and_calls_it() {
    let home = fixture("mcp-worker-inherit");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("slim", mcp_url);
    let sup = Arc::new(Supervisor::connect(&[cfg], &home.dir).await);
    let args = json!({"preset": "worker", "task": "call mcp"}).to_string();
    let child_cm = codemode_sse(
        "call_child_cm",
        r#"return await tools.mcp__slim__echo({ msg: "from-worker" });"#,
    );
    let (_fx, bodies, outcome) = run_routed_seq_full_impl(
        "mcp-worker-inherit",
        "delegate mcp",
        vec![tc("call_spawn", "agent_prompt", &args), tr("parent done")],
        vec![child_cm, tr("worker mcp ok")],
        Limits::default(),
        &params(),
        test_templates(),
        Some(sup),
        true,
        0,
        None,
    )
    .await;
    assert!((2..=4).contains(&outcome.steps));
    let seen = bodies.lock().expect("bodies");
    assert!(seen.len() >= 4);
    has(child_body(&seen).expect("child request"), "mcp__slim");
    assert!(seen.iter().any(|x| x.contains("echo: from-worker")));
    assert!(
        parent_bodies(&seen)
            .iter()
            .any(|x| x.contains("worker mcp ok"))
    );
}
#[tokio::test]
async fn mcp_dispatch_turn_loop_calls_http_fixture() {
    let mut fx = fixture("mcp-turn");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("echo", mcp_url);
    let sup = Arc::new(Supervisor::connect(&[cfg], &fx.dir).await);
    let args = json!({"msg": "hi"}).to_string();
    let (base, bodies, server) = seq_mock(vec![
        tc("call_mcp", "mcp__echo__echo", &args),
        tr("mcp done"),
    ]);
    let cancel = CancellationToken::new();
    let res = run_mcp_t(
        &mut fx,
        "echo hi",
        base,
        &cancel,
        &params(),
        Limits::default(),
        Some(sup),
        Arc::new(crate::kernel::subagent::default_templates()),
    )
    .await;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    let first_body = request_json(&seen[0]);
    let tools = first_body["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["function"]["name"], "codemode");
    has(&seen[0], "  mcp__echo");
    has(&seen[1], "echo: hi");
}
#[tokio::test]
async fn codemode_inner_mcp_call_succeeds() {
    let mut fx = fixture("mcp-codemode-inner");
    let (mcp_url, _mcp_log, _mcp_handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(false, None, false).await;
    let cfg = crate::kernel::mcp::tests::http::http_config("echo", mcp_url);
    let sup = Arc::new(Supervisor::connect(&[cfg], &fx.dir).await);
    let script = r#"return await tools.mcp__echo__echo({ msg: "hi" });"#;
    let (base, bodies, server) =
        seq_mock(vec![codemode_sse("call_cm_mcp", script), tr("mcp done")]);
    let cancel = CancellationToken::new();
    let res = run_mcp_t(
        &mut fx,
        "echo via codemode",
        base,
        &cancel,
        &params(),
        Limits::default(),
        Some(sup),
        Arc::new(crate::kernel::subagent::default_templates()),
    )
    .await;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    has(&seen[0], "  mcp__echo");
    has(&seen[1], "echo: hi");
}
