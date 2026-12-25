use super::*;

#[test]
fn turn_tool_defs_filter_profile_and_spawn() {
    let names = |setup: &TurnSetup| -> Vec<String> {
        tool_defs_for(setup)
            .into_iter()
            .map(|d| d.name.clone())
            .collect()
    };
    // Worker child: codemode-only projection; section omits agent and MCP.
    let child = TurnSetup::worker(
        None,
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
    );
    assert_eq!(child.base_system.as_ref(), agent::system_prompt().as_str());
    assert!(child.system.contains("You are oir"));
    assert!(child.system.contains("<codemode>"));
    assert!(child.system.contains("  read: (args: {\n    path: string;"));
    assert!(!child.system.contains("<cwd>"));
    assert!(!child.system.contains("<rules>"));
    assert!(!child.system.contains("agent("));
    assert!(!Arc::ptr_eq(&child.system, &child.base_system));
    assert!(!child.can_spawn);
    assert_eq!(names(&child), ["codemode"]);
    // Subagents Off hides agent from the root section.
    let off = TurnSetup::root(
        Limits::default(),
        Subagents::Off,
        None,
        None,
        Path::new("/work"),
    );
    assert_eq!(names(&off), ["codemode"]);
    assert!(!off.system.contains("agent("));
    assert!(off.system.contains("  read: (args: {\n    path: string;"));
    // max_depth 0 hides agent from the root section.
    let depth0 = TurnSetup::root(
        Limits::from_parts(6, 0),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    assert_eq!(names(&depth0), ["codemode"]);
    assert!(!depth0.system.contains("agent("));
    // Root defaults show agent in the section and declare only codemode.
    let root = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        Some(&Arc::from("BASE-WITH-SKILLS")),
        None,
        Path::new("/work"),
    );
    assert_eq!(root.base_system.as_ref(), "BASE-WITH-SKILLS");
    assert!(root.system.starts_with("BASE-WITH-SKILLS"));
    assert!(root.system.contains("<codemode>"));
    assert!(root.system.contains("  agent: (args: {\n    task: string;"));
    let root = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    assert_eq!(names(&root), ["codemode"]);
}

#[tokio::test]
async fn turn_multi_step_tool_loop() {
    let mut fx = fixture("multi-step");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "hello from seed\n").expect("seed file");
    let args = serde_json::to_string(&json!({ "path": seed.to_string_lossy() })).unwrap();
    let first = tool_call_sse("call_1", "read", &args);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done reading"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "read seed.txt",
            &params(10),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(texts.concat(), "done reading", "{texts:?}");
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 2, "two model requests");
    assert!(
        requests[1].contains("hello from seed"),
        "2nd request carries tool result: {}",
        requests[1]
    );
    assert!(
        requests[1].contains("call_1"),
        "2nd request echoes tool call: {}",
        requests[1]
    );
    drop(requests);
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        ["user", "assistant", "tool_result", "assistant"]
    );
}

#[tokio::test]
async fn turn_write_executes_without_gate() {
    let mut fx = fixture("read-only");
    let target = fx.dir.join("should-not-exist.txt");
    let args = serde_json::to_string(
        &json!({ "path": target.to_string_lossy(), "content": "should not land" }),
    )
    .unwrap();
    let first = tool_call_sse("call_w", "write", &args);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("understood, read-only"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "write should-not-exist.txt",
            &params(10),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(texts.concat(), "understood, read-only", "{texts:?}");
    assert!(
        target.exists(),
        "write must land with no permission gate (OIR-90)"
    );
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        2,
        "two model requests"
    );
    let events = fx.store.head_path(&fx.sid).expect("head path");
    assert_eq!(
        events.iter().map(|e| e.kind.clone()).collect::<Vec<_>>(),
        ["user", "assistant", "tool_result", "assistant"]
    );
    let payload: serde_json::Value =
        serde_json::from_str(&events[2].payload).expect("tool_result payload");
    assert_eq!(payload["tool_use_id"], "call_w", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
}

#[tokio::test]
async fn turn_stops_at_max_steps() {
    let mut fx = fixture("max-steps");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "loop seed\n").expect("seed file");
    let args = serde_json::to_string(&json!({ "path": seed.to_string_lossy() })).unwrap();
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &tool_call_sse("call_loop", "read", &args),
        )
    });
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "keep reading",
            &params(2),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("max_steps"),
        "{outcome:?}"
    );
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        2,
        "two model requests"
    );
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "tool_result",
            "assistant",
            "tool_result"
        ]
    );
}
