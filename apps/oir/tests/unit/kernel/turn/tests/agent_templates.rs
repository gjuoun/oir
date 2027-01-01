use super::*;
use crate::kernel::turn::agent_control::{kill_agent, prompt_active_error, steer_agent};
fn finder_template() -> subagent::Template {
    template(
        "finder",
        "finds things",
        "FINDER BODY: only find and report, never edit",
    )
}
#[tokio::test]
async fn turn_custom_template_child_gets_body_and_name() {
    let agent_args = json!({"task":"find x","preset":"finder",}).to_string();
    let (fx, bodies, _outcome) = run_routed_seq_full_impl(
        "agent-template",
        "delegate",
        vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")],
        vec![tr("FINDER REPORT")],
        Limits::default(),
        &params(),
        Arc::new(vec![finder_template()]),
        None,
        true,
        0,
        None,
    )
    .await;
    let (job_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child = fx.store.get_session(&job_id).unwrap().expect("child");
    assert_eq!(child.agent, "finder");
    let bodies = bodies.lock().expect("bodies");
    assert!(bodies.len() >= 3);
    let child_req = child_body(&bodies).expect("child request");
    has(child_req, "FINDER BODY");
    let __a0 = "agent_prompt — Delegate a self-contained task to a subagent job.";
    has(parent_bodies(&bodies)[0], __a0);
}
#[tokio::test]
async fn turn_no_templates_hides_agent_tool() {
    let fx = fixture("agent-no-templates");
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(Arc::new(Vec::new()), true);
    let __c1 = setup.reachable_defs();
    let names: Vec<String> = __c1.iter().map(|d| d.name.clone()).collect();
    assert!(
        !names
            .iter()
            .any(|n| subagent::TOOL_NAMES.contains(&n.as_str()))
    );
    assert!(names.iter().any(|n| n == "read"));
    assert!(
        !(setup.system.contains("agent_prompt: (args")
            || setup.system.contains("agent_steer: (args")
            || setup.system.contains("agent_kill: (args"))
    );
    let err = crate::kernel::turn::turn_subagent::validate_agent_call(
        "call_a",
        subagent::PROMPT_NAME,
        &json!({"task": "find x"}),
        &setup,
    )
    .unwrap_err();
    has(&err, "does not allow starting subagent jobs");
}
#[tokio::test]
async fn turn_resume_steer_and_kill_queued_child() {
    let mut fx = fixture("agent-resume-steer-kill");
    let responses = Arc::new(vec![tr("FIRST"), tr("SECOND")]);
    let (base, _bodies, server) = mock_http::start({
        let responses = responses.clone();
        move |n| {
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
    let opts = opts_for(&base);
    let first = json!({"preset": "worker", "task": "first job", "background": false});
    let __g0 = prep_fx(&mut fx, "call_1", &first, &tctx, &params, &cancel, &setup).await;
    let prep = __g0.expect("prepare first");
    let job_id = prep.plan.job_id.clone();
    let __a = &run_prep_child(&mut fx, &prep, &opts, &cancel).await;
    let __b = &"FIRST";
    assert_eq!(__a, __b);
    let resume = json!({"task": "second job", "child": job_id});
    let __g0 = prep_fx(&mut fx, "call_2", &resume, &tctx, &params, &cancel, &setup).await;
    let prep2 = __g0.expect("prepare resume");
    assert!(prep2.plan.resumed);
    assert_eq!(prep2.plan.job_id, job_id);
    let __a = &run_prep_child(&mut fx, &prep2, &opts, &cancel).await;
    let __b = &"SECOND";
    assert_eq!(__a, __b);
    let __a = kinds(&fx.store, &job_id);
    assert_eq!(__a, ["user", "assistant", "user", "assistant"]);
    assert_eq!(prompt_active_error(&fx.sid, &job_id), None);
    let err = steer_agent(&mut fx.store, &fx.sid, &job_id, "later")
        .expect_err("steer on a finished child must fail");
    has(&err, "agent_prompt");
    let qinput = json!({"preset": "worker", "task": "queued job"});
    let __g0 = prep_fx(&mut fx, "call_3", &qinput, &tctx, &params, &cancel, &setup).await;
    let queued = __g0.expect("prepare queued");
    let queued_id = queued.plan.job_id.clone();
    let __g0 = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel).await;
    let permit = __g0.expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        queued,
        &opts,
        &cancel,
        permit,
    ));
    let active_err = prompt_active_error(&fx.sid, &queued_id).expect("active child is active");
    has(&active_err, "agent_steer");
    let msg =
        steer_agent(&mut fx.store, &fx.sid, &queued_id, "focus on tests").expect("steer active");
    assert!(msg.contains("queued") || msg.contains("running"));
    let msg = kill_agent(&mut fx.store, &fx.sid, &queued_id).expect("kill active");
    has(&msg, "cancelled");
    let report = poll_report_for(&fx.sid, &queued_id, 10, "cancelled report").await;
    assert_eq!(report.status, "cancelled");
    assert!(report.wake);
    let row = jobs::get(&queued_id).expect("row");
    assert_eq!(row.state, jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(jobs::JobOutcome::Killed));
    let msg = kill_agent(&mut fx.store, &fx.sid, &queued_id).expect("kill idle is idempotent");
    has(&msg, "already idle");
    jobs::remove(&queued_id);
    server.abort();
}
#[test]
fn turn_steer_and_kill_running_child_via_registry() {
    let mut fx = fixture("agent-running-registry");
    let token = CancellationToken::new();
    let steer = VecSteer::default();
    let job_id = "s_running";
    jobs::remove(job_id);
    let spec = |id: &str, kind: jobs::JobKind| jobs::JobSpec {
        id: id.to_owned(),
        kind,
        state: jobs::JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: fx.sid.clone(),
        timeout_ms: None,
    };
    jobs::register(spec(job_id, jobs::JobKind::Agent));
    jobs::set_cancel(job_id, token.clone());
    let steer_handle = steer.clone();
    let __a0 = job_id;
    jobs::set_steer_handle(__a0, Arc::new(move |text: String| steer_handle.push(text)));
    let active_err = prompt_active_error(&fx.sid, job_id).expect("running child is active");
    has(&active_err, "agent_steer");
    let msg =
        steer_agent(&mut fx.store, &fx.sid, job_id, "change direction").expect("steer running");
    has(&msg, "running");
    assert_eq!(steer.source().take(), vec!["change direction".to_owned()]);
    let msg = kill_agent(&mut fx.store, &fx.sid, job_id).expect("kill running");
    has(&msg, "Kill sent");
    assert!(token.is_cancelled());
    jobs::remove(job_id);
    let err = kill_agent(&mut fx.store, &fx.sid, "s_nope").unwrap_err();
    has(&err, "s_nope");
    for (kind, id) in [
        (jobs::JobKind::Bash, "jobs-test-kind-bash"),
        (jobs::JobKind::Peer, "jobs-test-kind-peer"),
    ] {
        jobs::remove(id);
        let token = CancellationToken::new();
        assert!(jobs::register(spec(id, kind)));
        jobs::set_cancel(id, token.clone());
        let err = steer_agent(&mut fx.store, &fx.sid, id, "hi").unwrap_err();
        assert!(err.contains(id));
        let err = kill_agent(&mut fx.store, &fx.sid, id).unwrap_err();
        assert!(err.contains(id));
        assert!(!token.is_cancelled());
        jobs::remove(id);
    }
}
