use super::agent_support::*;
use super::*;

#[tokio::test]
async fn worker_codemode_inner_job_tools_reach_handler_via_process_template() {
    let mut fx = fixture("agent-tools-job-inner");
    let worker_tpl = subagent::Template {
        name: "worker".to_owned(),
        description: "job worker".to_owned(),
        model: None,
        effort: Some("low".to_owned()),
        context: subagent::Context::Fresh,
        tools: Some(vec!["codemode".to_owned(), "process".to_owned()]),
        prompt: "Use job tools.".to_owned(),
    };
    let spawn_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "list jobs"})).unwrap();
    let cm_script = "const l = await tools.job_list({}); const s = await tools.job_status({job_id: 'nope'}); return l + '|' + s;";
    let parents_seq: Arc<Vec<Vec<u8>>> = Arc::new(vec![
        sse_resp(&tool_call_sse("call_spawn", "agent_prompt", &spawn_args)),
        sse_resp(&text_sse("PARENT DONE")),
    ]);
    let children_seq: Arc<Vec<Vec<u8>>> = Arc::new(vec![
        codemode_sse("call_cm", cm_script),
        sse_resp(&text_sse("WORKER DONE")),
    ]);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        let parents_seq = parents_seq.clone();
        let children_seq = children_seq.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let parents_seq = parents_seq.clone();
            let children_seq = children_seq.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let n = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    children_seq[n.min(children_seq.len() - 1)].clone()
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    parents_seq[n.min(parents_seq.len() - 1)].clone()
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate job worker",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            Arc::new(vec![worker_tpl]),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(
        outcome.stop_reason.as_deref(),
        Some("end_turn"),
        "{outcome:?}"
    );
    let seen = bodies.lock().expect("bodies");
    let child_reqs: Vec<&String> = seen
        .iter()
        .filter(|b| b.contains("<active_agent"))
        .collect();
    assert!(
        child_reqs.len() >= 2,
        "child made 2 requests: {}",
        child_reqs.len()
    );
    let second = child_reqs[1];
    assert!(
        second.contains("[no jobs]"),
        "inner job_list reached handler: {second}"
    );
    assert!(
        second.contains("unknown job \\\"nope\\\""),
        "inner job_status reached handler: {second}"
    );
    assert!(
        !second.contains("run through the turn loop"),
        "not the exec error arm: {second}"
    );
}
