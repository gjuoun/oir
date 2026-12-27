use super::agent_support::*;
use super::*;
use crate::kernel::turn::agent_control::{kill_agent, steer_if_active};
use crate::kernel::turn::turn_subagent::{prepare_agent_call, run_prepared_child};

fn finder_template() -> subagent::Template {
    subagent::Template {
        name: "finder".to_owned(),
        description: "finds things".to_owned(),
        model: None,
        effort: None,
        context: subagent::Context::Fresh,
        background: true,
        prompt: "FINDER BODY: only find and report, never edit".to_owned(),
    }
}

#[tokio::test]
async fn turn_custom_template_child_gets_body_and_name() {
    let mut fx = fixture("agent-template");
    let agent_args = serde_json::to_string(&json!({
        "task": "find x",
        "subagent": "finder",
        "background": false,
    }))
    .unwrap();
    let responses = Arc::new(vec![
        sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
        sse_resp(&text_sse("FINDER REPORT")),
        sse_resp(&text_sse("DONE")),
    ]);
    let (base, bodies, server) = start_mock({
        let responses = responses.clone();
        move |n| {
            let idx = (n - 1).min(responses.len() - 1);
            responses[idx].clone()
        }
    });
    let cancel = CancellationToken::new();
    let templates = Arc::new(vec![finder_template()]);
    tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            templates,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
    let child = fx.store.get_session(&child_id).unwrap().expect("child");
    assert_eq!(child.agent, "finder");
    let bodies = bodies.lock().expect("bodies");
    assert_eq!(bodies.len(), 3, "parent+child+parent requests");
    assert!(
        bodies[1].contains("FINDER BODY"),
        "child request carries the template body: {}",
        &bodies[1][..400.min(bodies[1].len())]
    );
    assert!(
        bodies[0].contains("- finder"),
        "parent prompt lists the template"
    );
}

#[tokio::test]
async fn turn_no_templates_hides_agent_tool() {
    let fx = fixture("agent-no-templates");
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(Arc::new(Vec::new()), true);
    let names: Vec<String> = setup
        .reachable_defs()
        .iter()
        .map(|d| d.name.clone())
        .collect();
    assert!(
        !names.iter().any(|n| n == "agent"),
        "agent hidden: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "read"),
        "other tools remain: {names:?}"
    );
    assert!(
        !setup.system.contains("agent: (args"),
        "codemode prompt section has no agent declaration"
    );
    let err = crate::kernel::turn::turn_subagent::validate_agent_call(
        "call_a",
        &json!({"task": "find x"}),
        &setup,
    )
    .unwrap_err();
    assert!(err.contains("no sub-agents are available"), "{err}");
}

#[tokio::test]
async fn turn_resume_steer_and_kill_queued_child() {
    let mut fx = fixture("agent-resume-steer-kill");
    let responses = Arc::new(vec![
        sse_resp(&text_sse("FIRST")),
        sse_resp(&text_sse("SECOND")),
    ]);
    let (base, _bodies, server) = start_mock({
        let responses = responses.clone();
        move |n| {
            let idx = (n - 1).min(responses.len() - 1);
            responses[idx].clone()
        }
    });
    let setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    let params = params();
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let opts = opts_for(base);

    // First run, then continue the same child by child.
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        &json!({"task": "first job", "background": false}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare first");
    let child_id = prep.plan.child_id.clone();
    let mut no_events = |_e: TurnEvent| {};
    let out = run_prepared_child(&mut fx.store, &prep, &opts, &cancel, &mut no_events).await;
    assert_eq!(out.content, "FIRST");

    let prep2 = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_2",
        &json!({"task": "second job", "child": child_id}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare resume");
    assert!(prep2.plan.resumed);
    assert_eq!(prep2.plan.child_id, child_id);
    let out2 = run_prepared_child(&mut fx.store, &prep2, &opts, &cancel, &mut no_events).await;
    assert_eq!(out2.content, "SECOND");
    assert_eq!(
        kinds(&fx.store, &child_id),
        ["user", "assistant", "user", "assistant"],
        "resume continues the same child session"
    );

    // A finished child is not active: prompt falls through to continue
    // (already exercised above), never to steer.
    let steered =
        steer_if_active(&mut fx.store, &setup, &[], &child_id, "later").expect("inactive");
    assert_eq!(steered, None);

    // Steer + kill of a queued (not yet started) child.
    let queued = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_3",
        &json!({"task": "queued job"}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare queued");
    let queued_id = queued.plan.child_id.clone();
    let mut pending = vec![queued];
    let msg = steer_if_active(
        &mut fx.store,
        &setup,
        &pending,
        &queued_id,
        "focus on tests",
    )
    .expect("steer queued")
    .expect("queued child is active");
    assert!(msg.contains("queued"), "{msg}");
    let child_events = fx.store.head_path(&queued_id).unwrap();
    assert!(
        child_events
            .iter()
            .any(|e| e.kind == "steer" && e.payload.contains("focus on tests")),
        "steer event landed on the queued child: {child_events:?}"
    );
    let msg =
        kill_agent(&mut fx.store, &setup, &fx.sid, &mut pending, &queued_id).expect("kill queued");
    assert!(msg.contains("cancelled"), "{msg}");
    assert!(pending.is_empty(), "killed child dequeued");
    let parent_events = fx.store.head_path(&fx.sid).unwrap();
    let report = parent_events
        .iter()
        .rev()
        .find(|e| e.kind == "agent_report")
        .expect("cancelled report");
    let payload: serde_json::Value = serde_json::from_str(&report.payload).unwrap();
    assert_eq!(payload["status"], "cancelled");
    assert_eq!(payload["agent_id"], queued_id);
    assert_eq!(payload["child"], queued_id);
    // Kill is idempotent once the child is idle (session stays alive).
    let msg = kill_agent(&mut fx.store, &setup, &fx.sid, &mut pending, &queued_id)
        .expect("kill idle is idempotent");
    assert!(msg.contains("already idle"), "{msg}");
    server.abort();
}

#[test]
fn turn_steer_and_kill_running_child_via_registry() {
    let mut fx = fixture("agent-running-registry");
    let setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    let token = CancellationToken::new();
    let steer = VecSteer::default();
    {
        let mut reg = setup
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.insert(
            "s_running".to_owned(),
            RunningChild {
                cancel: token.clone(),
                steer: steer.clone(),
            },
        );
    }
    let msg = steer_if_active(&mut fx.store, &setup, &[], "s_running", "change direction")
        .expect("steer running")
        .expect("running child is active");
    assert!(msg.contains("running"), "{msg}");
    assert_eq!(steer.source().take(), vec!["change direction".to_owned()]);
    let msg = kill_agent(&mut fx.store, &setup, &fx.sid, &mut Vec::new(), "s_running")
        .expect("kill running");
    assert!(msg.contains("Kill sent"), "{msg}");
    assert!(token.is_cancelled(), "kill fired the child cancel token");
    // Unknown ids fail loudly instead of silently no-oping.
    let err = kill_agent(&mut fx.store, &setup, &fx.sid, &mut Vec::new(), "s_nope").unwrap_err();
    assert!(err.contains("s_nope"), "{err}");
}
