use super::*;
fn names(setup: &TurnSetup) -> Vec<String> {
    tool_defs_for(setup).into_iter().map(|d| d.name).collect()
}
#[test]
fn only_declares_codemode_alone() {
    let __a0 = Limits::default();
    let root = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    assert_eq!(names(&root), ["codemode"]);
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &Arc::from(agent::system_prompt());
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, None, None, None, None);
    assert_eq!(names(&child), ["codemode"]);
    let __a0 = Limits::default();
    let mut with_mcp = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    with_mcp.mcp = Some(Arc::new(Supervisor::with_catalog_for_test(vec![mcp_def(
        "echo",
        "echo",
        "Echo a message back",
    )])));
    with_mcp.apply_codemode_section();
    assert_eq!(names(&with_mcp), ["codemode"]);
    has(&with_mcp.system, "- **MCP Servers**");
    has(&with_mcp.system, "  mcp__echo\n");
}
#[tokio::test]
async fn request_carries_section() {
    let mut fx = fixture("codemode-only-request");
    let (base, bodies, server) = text_mock("done");
    let cancel = CancellationToken::new();
    let __a0 = &server;
    let __a1 = run_events_t(&mut fx, "hi", base, &cancel, &params(), Limits::default()).await;
    ok(__a0, __a1, 1);
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 1);
    let body = request_json(&seen[0]);
    assert_eq!(declared_tool_names(&body), ["codemode"]);
    let description = body["tools"][0]["function"]["description"]
        .as_str()
        .unwrap_or_default();
    has(description, "api.get(name)");
    has(
        description,
        "The <codemode> section lists the available tools",
    );
    lacks(description, "allSettled");
    let system = system_text(&body);
    has(&system, "<codemode>");
    let __a0 = "  read — Read a text file with line-numbered output, or list a directory.";
    has(&system, __a0);
    has(
        &system,
        "  bash — Run a shell command in the workspace; returns combined stdout/stderr and the exit code.",
    );
    has(&system, "- **Tool lookup**");
    lacks(&system, "  read: (args: {");
    let cwd_path = fx.dir.to_string_lossy();
    assert!(system.contains(&format!("<cwd>\n{cwd_path}\n</cwd>")));
    lacks(&system, "<rules>");
    let __a0 = "Reply concisely, naming every file path you read or change.";
    has(&system, __a0);
    lacks(&system, "instead of cat or sed");
    lacks(&system, "allSettled");
    let pos = |needle: &str| {
        system
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in {system}"))
    };
    assert!(pos("You are oir") < pos("<codemode>"));
    assert!(pos("</codemode>") < pos("<cwd>"));
    assert!(system.ends_with(&format!("<cwd>\n{cwd_path}\n</cwd>")));
}
#[tokio::test]
async fn system_stable_across_steps() {
    let mut fx = fixture("codemode-only-stable");
    let (base, bodies, server) = seq_mock(vec![codemode_sse("call_cm", "return 1;"), tr("done")]);
    let cancel = CancellationToken::new();
    let __a0 = &server;
    let __a1 = run_events_t(&mut fx, "run", base, &cancel, &params(), Limits::default()).await;
    ok(__a0, __a1, 2);
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2);
    let first_body = request_json(&seen[0]);
    let second_body = request_json(&seen[1]);
    let system = system_text(&first_body);
    let cwd_path = fx.dir.to_string_lossy();
    assert!(system.contains(&format!("<cwd>\n{cwd_path}\n</cwd>")));
    lacks(&system, "<rules>");
    assert_eq!(system, system_text(&second_body));
    assert_eq!(declared_tool_names(&first_body), ["codemode"]);
    assert_eq!(declared_tool_names(&second_body), ["codemode"]);
}
