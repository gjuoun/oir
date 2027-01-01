use super::*;
#[tokio::test]
async fn turn_worker_setup_inherits_base_prompt_and_hooks() {
    let mut fx = fixture("agent-shared-setup");
    let base: Arc<str> = Arc::from("BASE-SHARED");
    let mut parent_setup =
        TurnSetup::root(Limits::default(), Subagents::On, Some(&base), None, &fx.dir);
    parent_setup.set_templates(test_templates(), true);
    let hooks = Arc::new(vec![hook(HookEvent::SessionStart, "true".to_owned())]);
    let mut p = params();
    p.hooks = hooks.clone();
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let input = json!({"task": "inherits", "preset": "worker"});
    let __a0 = &mut fx.store;
    let __a1 = &parent_setup;
    let __t = prep_agent(__a0, &fx.sid, "call_a", &input, &tctx, &p, &cancel, __a1);
    let prep = __t.await.expect("prepare worker");
    assert!(
        prep.setup
            .base_system
            .starts_with("BASE-SHARED\n\n<active_agent name=\"worker\"/>\n\n<role>")
    );
    assert!(prep.setup.system.starts_with(&format!(
        "BASE-SHARED\n\n<active_agent name=\"worker\"/>\n\n{}",
        TEST_WORKER_PROMPT.trim()
    )));
    assert!(prep.setup.system.contains("\n\n<codemode>"));
    assert!(
        !prep
            .setup
            .system
            .contains("Your final message must be a single JSON value")
    );
    assert!(Arc::ptr_eq(&prep.params.hooks, &hooks));
}
#[test]
fn worker_tool_defs_shared_arc_is_codemode_only() {
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &Arc::from(agent::system_prompt());
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, None, None, None, None);
    let defs1 = tool_defs_arc(&child);
    let defs2 = tool_defs_arc(&child);
    assert!(Arc::ptr_eq(&defs1, &defs2));
    let names: Vec<&str> = defs1.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["codemode"]);
    let __a0 = Limits::default();
    let root = TurnSetup::root(__a0, Subagents::On, None, None, Path::new("/work"));
    let root_names: Vec<String> = tool_defs_for(&root).into_iter().map(|d| d.name).collect();
    assert_eq!(root_names, ["codemode"]);
    let child_defs = tool_defs_arc(&child);
    assert!(Arc::ptr_eq(&child_defs, &defs1));
}
