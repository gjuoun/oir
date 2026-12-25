use super::hooks_support::hook;
use super::*;
use crate::kernel::hooks::HookEvent;
use crate::kernel::turn::turn_subagent::prepare_agent_call;

#[tokio::test]
async fn turn_worker_setup_inherits_base_prompt_and_hooks() {
    let mut fx = fixture("agent-shared-setup");
    let base: Arc<str> = Arc::from("BASE-SHARED");
    let parent_setup =
        TurnSetup::root(Limits::default(), Subagents::On, Some(&base), None, &fx.dir);
    let hooks = Arc::new(vec![hook(HookEvent::SessionStart, "true".to_owned())]);
    let mut p = params(10);
    p.hooks = hooks.clone();
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();

    let input = json!({"task": "inherits"});
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_a",
        &input,
        &tctx,
        &p,
        &cancel,
        &parent_setup,
    )
    .await
    .expect("prepare worker");
    assert_eq!(prep.setup.base_system.as_ref(), "BASE-SHARED");
    assert!(prep.setup.system.starts_with("BASE-SHARED\n\n<codemode>"));
    assert!(
        !prep
            .setup
            .system
            .contains("Your final message must be a single JSON value")
    );
    assert!(
        Arc::ptr_eq(&prep.params.hooks, &hooks),
        "hooks shared as Arc"
    );

    let schema_input = json!({"task": "structured", "output_schema": {"type": "object"}});
    let prep2 = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_b",
        &schema_input,
        &tctx,
        &p,
        &cancel,
        &parent_setup,
    )
    .await
    .expect("prepare worker with schema");
    assert!(
        prep2
            .setup
            .system
            .contains("Your final message must be a single JSON value"),
        "{}",
        prep2.setup.system
    );
    assert!(
        prep2.setup.system.contains("JSON Schema"),
        "{}",
        prep2.setup.system
    );
    assert!(
        !Arc::ptr_eq(&prep2.setup.system, &parent_setup.base_system),
        "schema instruction is a new Arc"
    );
    assert!(Arc::ptr_eq(
        &prep2.setup.base_system,
        &parent_setup.base_system
    ));
}

#[test]
fn worker_tool_defs_shared_arc_is_codemode_only() {
    let defs1 = worker_tool_defs();
    let defs2 = worker_tool_defs();
    assert!(
        Arc::ptr_eq(&defs1, &defs2),
        "worker defs are process-shared"
    );
    let names: Vec<&str> = defs1.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["codemode"]);
    let root = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        None,
        None,
        Path::new("/work"),
    );
    let root_names: Vec<String> = tool_defs_for(&root).into_iter().map(|d| d.name).collect();
    assert_eq!(root_names, ["codemode"]);
    let child = TurnSetup::worker(
        None,
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
    );
    let child_defs = tool_defs_arc(&child);
    assert!(
        Arc::ptr_eq(&child_defs, &defs1),
        "worker setup uses the process-wide shared Arc"
    );
}
