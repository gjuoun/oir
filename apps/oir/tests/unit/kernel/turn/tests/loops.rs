use super::*;
#[test]
fn turn_tool_defs_filter_profile_and_spawn() {
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &Arc::from(agent::system_prompt());
    let __a4 = Some(Arc::from("/work"));
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, __a4, None, None, None);
    assert_eq!(child.base_system.as_ref(), agent::system_prompt().as_str());
    assert!(child.system.contains("You are oir"));
    assert!(child.system.contains("<codemode>"));
    assert!(
        child
            .system
            .contains("  read — Read a text file with line-numbered output, or list a directory.")
    );
    assert!(child.system.ends_with("<cwd>\n/work\n</cwd>"));
    assert!(!child.system.contains("<rules>"));
    assert!(!child.system.contains("agent("));
    assert!(!Arc::ptr_eq(&child.system, &child.base_system));
    assert!(!child.can_spawn);
    assert_eq!(tool_names(&child), ["codemode"]);
    let finder = template("finder", "finds things", "F");
    let __a0 = Limits::default();
    let mut explicit = TurnSetup::root(__a0, Subagents::Explicit, None, None, Path::new("/work"));
    let __a0 = Arc::new(vec![template("finder", "finds things", "F")]);
    explicit.set_templates(__a0, true);
    assert!(
        explicit
            .system
            .contains("  agent_prompt — Delegate a self-contained task to a subagent job.")
    );
    for tool in [
        "agent_prompt —",
        "agent_steer —",
        "agent_kill —",
        "peer_prompt —",
        "peer_steer —",
        "peer_kill —",
    ] {
        assert!(!child.system.contains(tool));
    }
    let mut root = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        Some(&Arc::from("BASE-WITH-SKILLS")),
        None,
        Path::new("/work"),
    );
    root.set_templates(Arc::new(vec![finder]), true);
    assert_eq!(root.base_system.as_ref(), "BASE-WITH-SKILLS");
    assert!(root.system.starts_with("BASE-WITH-SKILLS"));
    assert!(root.system.contains("<codemode>"));
    assert!(
        root.system
            .contains("  agent_prompt — Delegate a self-contained task to a subagent job.")
    );
    assert!(
        root.system
            .contains("  agent_steer — Send instructions to a running or queued subagent job.")
    );
    assert!(
        root.system
            .contains("  agent_kill — Cancel a subagent job's current turn.")
    );
    let __a0 = Limits::default();
    let root = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    assert_eq!(tool_names(&root), ["codemode"]);
}
#[tokio::test]
async fn turn_multi_step_tool_loop() {
    let mut fx = fixture("multi-step");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "hello from seed\n").expect("seed file");
    let args = json!({ "path": seed.to_string_lossy() }).to_string();
    let (base, bodies, server) = seq_mock(vec![tc("call_1", "read", &args), tr("done reading")]);
    let cancel = CancellationToken::new();
    let (res, texts) = run_turn_text(&mut fx, "read seed.txt", base, &cancel).await;
    ok(&server, res, 2);
    assert_eq!(texts.concat(), "done reading");
    let requests = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    has(&requests[1], "hello from seed");
    has(&requests[1], "call_1");
    drop(requests);
    let __a = kinds(&fx.store, &fx.sid);
    assert_eq!(__a, ["user", "assistant", "tool_result", "assistant"]);
}
#[tokio::test]
async fn turn_write_executes_without_gate() {
    let mut fx = fixture("read-only");
    let target = fx.dir.join("should-not-exist.txt");
    let args =
        json!({ "path": target.to_string_lossy(), "content": "should not land" }).to_string();
    let (base, bodies, server) = seq_mock(vec![
        tc("call_w", "write", &args),
        tr("understood, read-only"),
    ]);
    let cancel = CancellationToken::new();
    let (res, texts) = run_turn_text(&mut fx, "write should-not-exist.txt", base, &cancel).await;
    ok(&server, res, 2);
    assert_eq!(texts.concat(), "understood, read-only");
    assert!(target.exists());
    assert_eq!(bodies.lock().expect("bodies").len(), 2);
    let events = events_of(&fx);
    let __a = events.iter().map(|e| e.kind.clone()).collect::<Vec<_>>();
    assert_eq!(__a, ["user", "assistant", "tool_result", "assistant"]);
    let payload = parse_json(&events[2].payload);
    assert_eq!(payload["tool_use_id"], "call_w");
    assert_eq!(payload["is_error"], false);
}
