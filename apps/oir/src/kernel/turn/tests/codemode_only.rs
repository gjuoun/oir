use super::*;

fn request_json(request: &str) -> serde_json::Value {
    let body = request
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or(request)
        .trim_start();
    serde_json::from_str(body).expect("request json")
}

fn system_text(body: &serde_json::Value) -> String {
    body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| matches!(m["role"].as_str(), Some("system" | "developer")))
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .expect("system message")
}

fn declared_tool_names(body: &serde_json::Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["function"]["name"].as_str())
        .map(str::to_owned)
        .collect()
}

fn names(setup: &TurnSetup) -> Vec<String> {
    tool_defs_for(setup).into_iter().map(|d| d.name).collect()
}

#[test]
fn only_declares_codemode_alone() {
    let root = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    assert_eq!(names(&root), ["codemode"]);
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
        None,
        None,
        None,
        None,
    );
    assert_eq!(names(&child), ["codemode"]);
    let mut with_mcp = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    with_mcp.mcp = Some(Arc::new(Supervisor::with_catalog_for_test(vec![
        McpToolDef {
            server: "echo".to_owned(),
            name: "echo".to_owned(),
            description: "Echo a message back".to_owned(),
            input_schema: json!({"type": "object"}),
        },
    ])));
    with_mcp.apply_codemode_section();
    assert_eq!(names(&with_mcp), ["codemode"]);
    assert!(
        with_mcp.system.contains("- **MCP Servers**"),
        "{}",
        with_mcp.system
    );
    assert!(
        with_mcp.system.contains("  mcp__echo\n"),
        "{}",
        with_mcp.system
    );
}

#[tokio::test]
async fn request_carries_section() {
    let mut fx = fixture("codemode-only-request");
    let (base, bodies, server) = start_mock(|_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("done"),
        )
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events(
            &mut fx.store,
            &fx.sid,
            "hi",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 1);
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 1);
    let body = request_json(&seen[0]);
    assert_eq!(declared_tool_names(&body), ["codemode"]);
    let description = body["tools"][0]["function"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(
        description.contains("api.get(name)"),
        "codemode description: {description}"
    );
    assert!(
        description.contains("The <codemode> section lists the available tools"),
        "codemode description: {description}"
    );
    assert!(
        !description.contains("allSettled"),
        "codemode description must not mention allSettled: {description}"
    );
    let system = system_text(&body);
    assert!(system.contains("<codemode>"), "{system}");
    assert!(
        system
            .contains("  read — Read a text file with line-numbered output, or list a directory."),
        "{system}"
    );
    assert!(
        system.contains("  bash — Run a shell command in the workspace; returns combined stdout/stderr and the exit code."),
        "{system}"
    );
    assert!(system.contains("- **Tool lookup**"), "{system}");
    assert!(
        !system.contains("  read: (args: {"),
        "signatures must not be inlined: {system}"
    );
    let cwd_path = fx.dir.to_string_lossy();
    assert!(
        system.contains(&format!("<cwd>\n{cwd_path}\n</cwd>")),
        "cwd section missing working dir: {system}"
    );
    assert!(!system.contains("<rules>"), "{system}");
    assert!(
        system.contains("Reply concisely, naming every file path you read or change."),
        "base preamble: {system}"
    );
    assert!(
        !system.contains("instead of cat or sed"),
        "old read-vs-cat rule must be gone: {system}"
    );
    assert!(
        !system.contains("allSettled"),
        "system prompt must not mention allSettled: {system}"
    );
    let pos = |needle: &str| {
        system
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in {system}"))
    };
    assert!(pos("You are oir") < pos("<codemode>"), "{system}");
    assert!(pos("</codemode>") < pos("<cwd>"), "{system}");
    assert!(
        system.ends_with(&format!("<cwd>\n{cwd_path}\n</cwd>")),
        "{system}"
    );
}

#[tokio::test]
async fn system_stable_across_steps() {
    let mut fx = fixture("codemode-only-stable");
    let first = codemode_sse("call_cm", "return 1;");
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            first.clone()
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events(
            &mut fx.store,
            &fx.sid,
            "run",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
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
    assert_eq!(seen.len(), 2);
    let first_body = request_json(&seen[0]);
    let second_body = request_json(&seen[1]);
    let system = system_text(&first_body);
    let cwd_path = fx.dir.to_string_lossy();
    assert!(
        system.contains(&format!("<cwd>\n{cwd_path}\n</cwd>")),
        "{system}"
    );
    assert!(!system.contains("<rules>"), "{system}");
    assert_eq!(
        system,
        system_text(&second_body),
        "system bytes stable across steps"
    );
    assert_eq!(declared_tool_names(&first_body), ["codemode"]);
    assert_eq!(declared_tool_names(&second_body), ["codemode"]);
}
