use super::agent_support::*;
use super::*;
use crate::kernel::turn::agent_control::{kill_agent, prompt_active_error, steer_agent};
use crate::kernel::turn::turn_subagent::{first_prompt, prepare_agent_call, run_prepared_child};
fn finder_template() -> subagent::Template {
    subagent::Template {
        name: "finder".to_owned(),
        description: "finds things".to_owned(),
        model: None,
        effort: None,
        context: subagent::Context::Fresh,
        tools: None,
        prompt: "FINDER BODY: only find and report, never edit".to_owned(),
    }
}
#[tokio::test]
async fn turn_custom_template_child_gets_body_and_name() {
    let agent_args = serde_json::to_string(&json!({
        "task": "find x",
        "preset": "finder",
    }))
    .unwrap();
    let (fx, bodies, _outcome) = run_routed_seq_full_impl(
        "agent-template",
        "delegate",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("DONE")),
        ],
        vec![sse_resp(&text_sse("FINDER REPORT"))],
        Limits::default(),
        &params(),
        Arc::new(vec![finder_template()]),
        None,
        true,
    )
    .await;
    let (job_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child = fx.store.get_session(&job_id).unwrap().expect("child");
    assert_eq!(child.agent, "finder");
    let bodies = bodies.lock().expect("bodies");
    assert!(bodies.len() >= 3, "parent+child+parent requests");
    let child_req = child_body(&bodies).expect("child request");
    assert!(
        child_req.contains("FINDER BODY"),
        "child request carries the template body: {}",
        &child_req[..400.min(child_req.len())]
    );
    assert!(
        parent_bodies(&bodies)[0]
            .contains("agent_prompt — Delegate a self-contained task to a subagent job."),
        "parent prompt lists the agent_prompt tool"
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
        !names
            .iter()
            .any(|n| subagent::TOOL_NAMES.contains(&n.as_str())),
        "agent tools hidden: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "read"),
        "other tools remain: {names:?}"
    );
    assert!(
        !(setup.system.contains("agent_prompt: (args")
            || setup.system.contains("agent_steer: (args")
            || setup.system.contains("agent_kill: (args")),
        "codemode prompt section has no agent declarations"
    );
    let err = crate::kernel::turn::turn_subagent::validate_agent_call(
        "call_a",
        subagent::PROMPT_NAME,
        &json!({"task": "find x"}),
        &setup,
    )
    .unwrap_err();
    assert!(
        err.contains("does not allow starting subagent jobs"),
        "{err}"
    );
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
            // Slow third request: the queued-kill section below kills
            // the real executor job while this response is in flight.
            if n >= 3 {
                std::thread::sleep(std::time::Duration::from_millis(600));
            }
            let idx = (n - 1).min(responses.len() - 1);
            responses[idx].clone()
        }
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), true);
    let params = params();
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let opts = opts_for(base);
    // First run, then continue the same child by child.
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "first job", "background": false}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare first");
    let job_id = prep.plan.job_id.clone();
    let mut no_events = |_e: TurnEvent| {};
    let out = run_prepared_child(
        &mut fx.store,
        &prep,
        &opts,
        first_prompt(&prep),
        &cancel,
        &mut no_events,
    )
    .await;
    assert_eq!(out.content, "FIRST");
    let prep2 = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_2",
        subagent::PROMPT_NAME,
        &json!({"task": "second job", "child": job_id}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare resume");
    assert!(prep2.plan.resumed);
    assert_eq!(prep2.plan.job_id, job_id);
    let out2 = run_prepared_child(
        &mut fx.store,
        &prep2,
        &opts,
        first_prompt(&prep2),
        &cancel,
        &mut no_events,
    )
    .await;
    assert_eq!(out2.content, "SECOND");
    assert_eq!(
        kinds(&fx.store, &job_id),
        ["user", "assistant", "user", "assistant"],
        "resume continues the same child session"
    );
    // A finished child is not active: prompt falls through to continue
    // (already exercised above), never to steer.
    assert_eq!(prompt_active_error(&fx.sid, &job_id), None);
    let err = steer_agent(&mut fx.store, &fx.sid, &job_id, "later")
        .expect_err("steer on a finished child must fail");
    assert!(err.contains("agent_prompt"), "{err}");
    // Queued kill goes through the REAL executor (S6): submit, then
    // kill while the slow child is still in flight; the executor
    // must settle cancelled and enqueue the cancelled report.
    let queued = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_3",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "queued job"}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare queued");
    let queued_id = queued.plan.job_id.clone();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        queued,
        &opts,
        &cancel,
        permit,
    ));
    let active_err = prompt_active_error(&fx.sid, &queued_id).expect("active child is active");
    assert!(active_err.contains("agent_steer"), "{active_err}");
    let msg =
        steer_agent(&mut fx.store, &fx.sid, &queued_id, "focus on tests").expect("steer active");
    assert!(msg.contains("queued") || msg.contains("running"), "{msg}");
    let msg = kill_agent(&mut fx.store, &fx.sid, &queued_id).expect("kill active");
    assert!(msg.contains("cancelled"), "{msg}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let report = loop {
        let done = crate::kernel::jobs::take_completed(&fx.sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == queued_id) {
            break r;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cancelled report never landed"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(report.status, "cancelled", "{}", report.content);
    // Logged (r2): agent_kill cancels only job_token, so the
    // parent-stopped wake suppression must not fire.
    assert!(report.wake, "agent_kill report wakes the parent");
    let row = crate::kernel::jobs::get(&queued_id).expect("row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
    let msg = kill_agent(&mut fx.store, &fx.sid, &queued_id).expect("kill idle is idempotent");
    assert!(msg.contains("already idle"), "{msg}");
    crate::kernel::jobs::remove(&queued_id);
    server.abort();
}
#[test]
fn turn_steer_and_kill_running_child_via_registry() {
    let mut fx = fixture("agent-running-registry");
    let token = CancellationToken::new();
    let steer = VecSteer::default();
    let job_id = "s_running";
    crate::kernel::jobs::remove(job_id);
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Agent,
        state: crate::kernel::jobs::JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: fx.sid.clone(),
        timeout_ms: None,
    });
    crate::kernel::jobs::set_cancel(job_id, token.clone());
    let steer_handle = steer.clone();
    crate::kernel::jobs::set_steer_handle(
        job_id,
        std::sync::Arc::new(move |text: String| steer_handle.push(text)),
    );
    let active_err = prompt_active_error(&fx.sid, job_id).expect("running child is active");
    assert!(active_err.contains("agent_steer"), "{active_err}");
    let msg =
        steer_agent(&mut fx.store, &fx.sid, job_id, "change direction").expect("steer running");
    assert!(msg.contains("running"), "{msg}");
    assert_eq!(steer.source().take(), vec!["change direction".to_owned()]);
    let msg = kill_agent(&mut fx.store, &fx.sid, job_id).expect("kill running");
    assert!(msg.contains("Kill sent"), "{msg}");
    assert!(token.is_cancelled(), "kill fired the child cancel token");
    crate::kernel::jobs::remove(job_id);
    let err = kill_agent(&mut fx.store, &fx.sid, "s_nope").unwrap_err();
    assert!(err.contains("s_nope"), "{err}");
    // S2: bash/peer rows are not agent jobs: steer/kill must not fake
    // success on them and must not fire their cancel tokens.
    for (kind, id) in [
        (crate::kernel::jobs::JobKind::Bash, "jobs-test-kind-bash"),
        (crate::kernel::jobs::JobKind::Peer, "jobs-test-kind-peer"),
    ] {
        crate::kernel::jobs::remove(id);
        let token = CancellationToken::new();
        assert!(crate::kernel::jobs::register(
            crate::kernel::jobs::JobSpec {
                id: id.to_owned(),
                kind,
                state: crate::kernel::jobs::JobState::Running,
                name: String::new(),
                notify: true,
                owner_sid: fx.sid.clone(),
                timeout_ms: None,
            }
        ));
        crate::kernel::jobs::set_cancel(id, token.clone());
        let err = steer_agent(&mut fx.store, &fx.sid, id, "hi").unwrap_err();
        assert!(err.contains(id), "steer {kind:?}: {err}");
        let err = kill_agent(&mut fx.store, &fx.sid, id).unwrap_err();
        assert!(err.contains(id), "kill {kind:?}: {err}");
        assert!(!token.is_cancelled(), "{kind:?} token must not fire");
        crate::kernel::jobs::remove(id);
    }
}
