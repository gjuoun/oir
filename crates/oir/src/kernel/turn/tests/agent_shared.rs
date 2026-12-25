use super::hooks_support::hook;
use super::*;
use crate::kernel::hooks::HookEvent;
use crate::kernel::turn::turn_subagent::{child_gate, prepare_agent_call};

#[tokio::test]
async fn turn_worker_setup_inherits_base_prompt_hooks_and_gate_mode() {
    let mut fx = fixture("agent-shared-setup");
    let base: Arc<str> = Arc::from("BASE-SHARED");
    let parent_setup = TurnSetup::root(Limits::default(), Subagents::On, Some(&base), None);
    let hooks = Arc::new(vec![hook(HookEvent::SessionStart, "true".to_owned())]);
    let mut p = params(10);
    p.hooks = hooks.clone();
    let gate = GateCtx::new(&fx.dir, PermissionMode::ReadOnly);
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();

    let input = json!({"task": "inherits"});
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_a",
        &input,
        &gate,
        &tctx,
        &p,
        &cancel,
        &parent_setup,
    )
    .await
    .expect("prepare worker");
    assert!(
        Arc::ptr_eq(&prep.setup.system, &parent_setup.base_system),
        "worker without output_schema shares the base system Arc"
    );
    assert!(
        Arc::ptr_eq(&prep.params.hooks, &hooks),
        "hooks shared as Arc"
    );
    assert_eq!(prep.gate.mode, gate.mode);
    assert_eq!(prep.gate.mode, PermissionMode::ReadOnly);

    let schema_input = json!({"task": "structured", "output_schema": {"type": "object"}});
    let prep2 = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_b",
        &schema_input,
        &gate,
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
fn child_gate_reuses_parent_same_cwd_and_adds_worktree_cwd() {
    let root = temp_dir("child-gate");
    let work = root.join("work");
    let wt = root.join("wt");
    let extra = root.join("extra");
    for d in [&work, &wt, &extra] {
        std::fs::create_dir_all(d).expect("dir");
    }
    let parent =
        GateCtx::new(&work, PermissionMode::Auto).with_write_roots(std::slice::from_ref(&extra));
    let same = child_gate(&parent, &work);
    assert_eq!(same.cwd, parent.cwd);
    assert_eq!(same.home, parent.home);
    assert_eq!(same.mode, parent.mode);
    assert_eq!(format!("{:?}", same.rules), format!("{:?}", parent.rules));
    assert_eq!(same.write_roots, parent.write_roots);
    assert_eq!(same.config_dir, parent.config_dir);

    let child = child_gate(&parent, &wt);
    let target = crate::kernel::gate::canonical_path(&parent.cwd, &parent.home, &wt);
    assert_eq!(child.cwd, target);
    assert_ne!(child.cwd, parent.cwd);
    assert_eq!(child.mode, parent.mode);
    assert_eq!(format!("{:?}", child.rules), format!("{:?}", parent.rules));
    assert_eq!(child.home, parent.home);
    for rootp in &parent.write_roots {
        assert!(
            child.write_roots.contains(rootp),
            "parent root {rootp:?} missing from {:?}",
            child.write_roots
        );
    }
    assert!(
        child.write_roots.contains(&target),
        "worktree cwd {target:?} missing from {:?}",
        child.write_roots
    );
}

#[test]
fn worker_tool_defs_shared_arc_is_root_minus_agent() {
    let defs1 = worker_tool_defs();
    let defs2 = worker_tool_defs();
    assert!(
        Arc::ptr_eq(&defs1, &defs2),
        "worker defs are process-shared"
    );
    let names: Vec<&str> = defs1.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(
        names,
        ["read", "write", "edit", "bash", "process", "codemode"]
    );
    let root = TurnSetup::root(Limits::default(), Subagents::On, None, None);
    let root_names: Vec<String> = tool_defs_for(&root).into_iter().map(|d| d.name).collect();
    assert_eq!(
        root_names,
        [
            "read", "write", "edit", "bash", "process", "agent", "codemode"
        ]
    );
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
