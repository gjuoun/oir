use super::*;
pub(crate) const TEST_WORKER_PROMPT: &str = "<role>\n\nYou are a worker agent: an isolated-context subagent that completes the task you were given.\n\nWhen finished, reply with a concise report.\n\n</role>";
pub(crate) fn test_templates() -> Arc<Vec<subagent::Template>> {
    Arc::new(vec![template("worker", "test worker", TEST_WORKER_PROMPT)])
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prep_agent(
    store: &mut Store,
    sid: &str,
    call_id: &str,
    input: &serde_json::Value,
    tctx: &ToolCtx,
    tp: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
) -> Result<crate::kernel::turn::turn_subagent::PreparedAgent, String> {
    crate::kernel::turn::turn_subagent::prepare_agent_call(
        store,
        sid,
        call_id,
        crate::kernel::subagent::PROMPT_NAME,
        input,
        tctx,
        tp,
        cancel,
        setup,
    )
    .await
}
pub(crate) async fn submit_prep(
    store: Store,
    sid: &str,
    prep: crate::kernel::turn::turn_subagent::PreparedAgent,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> (String, bool) {
    let child_id = prep.plan.job_id.clone();
    let __c1 = crate::kernel::turn::agent_executor::acquire_slot(20, cancel);
    let permit = __c1.await.expect("slot");
    let ok = crate::kernel::turn::agent_executor::submit(store, sid, prep, opts, cancel, permit);
    (child_id, ok)
}
pub(crate) fn sse_resp(body: &str) -> Vec<u8> {
    http_response("200 OK", "content-type: text/event-stream\r\n", body)
}
#[test]
fn prepared_agent_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<crate::kernel::turn::turn_subagent::PreparedAgent>();
}
pub(crate) async fn poll_report(sid: &str, job_id: &str) -> jobs::CompletedAgent {
    poll_report_for(sid, job_id, 10, "report never landed").await
}
pub(crate) async fn poll_report_for(
    sid: &str,
    job_id: &str,
    secs: u64,
    label: &str,
) -> jobs::CompletedAgent {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let done = jobs::take_completed(sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == job_id) {
            return r;
        }
        let __a = std::time::Instant::now() < deadline;
        assert!(__a, "{label} for job {job_id} never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
pub(crate) fn job_id_from_spawn(store: &Store, sid: &str) -> (String, i64) {
    let events = store.head_path(sid).expect("head path");
    let spawn = events
        .iter()
        .find(|e| e.kind == "agent_spawn")
        .expect("agent_spawn");
    let payload: serde_json::Value = parse_json(&spawn.payload);
    (
        payload["job_id"].as_str().expect("job id").to_owned(),
        spawn.id,
    )
}
pub(crate) fn two_agent_calls_sse(args1: &str, args2: &str) -> String {
    let (h1, t1) = args1.split_at(args1.len() / 2);
    let (h2, t2) = args2.split_at(args2.len() / 2);
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"agent_prompt","arguments":h1}},{"index":1,"id":"call_b","type":"function","function":{"name":"agent_prompt","arguments":h2}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t1}},{"index":1,"function":{"arguments":t2}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_routed(
    tag: &str,
    parent_prompt: &str,
    first_parent: Vec<u8>,
    later_parent: &str,
    child_reports: &[&str],
    limits: Limits,
    child_delay_ms: u64,
) -> (
    Fixture,
    Arc<Mutex<Vec<String>>>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let max_active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parent_responses = vec![first_parent, sse_resp(&text_sse(later_parent))];
    let child_responses: Vec<Vec<u8>> = child_reports
        .iter()
        .map(|r| sse_resp(&text_sse(r)))
        .collect();
    let (fx, bodies, _outcome) = run_routed_seq_full_impl(
        tag,
        parent_prompt,
        parent_responses,
        child_responses,
        limits,
        &params(),
        test_templates(),
        None,
        true,
        child_delay_ms,
        Some(max_active.clone()),
    )
    .await;
    (fx, bodies, max_active)
}
pub(crate) fn parent_bodies(seen: &[String]) -> Vec<&String> {
    seen.iter()
        .filter(|b| !b.contains("<active_agent"))
        .collect()
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_routed_seq_full_impl(
    tag: &str,
    parent_prompt: &str,
    parent_responses: Vec<Vec<u8>>,
    child_responses: Vec<Vec<u8>>,
    limits: Limits,
    turn_params: &TurnParams,
    templates: Arc<Vec<subagent::Template>>,
    mcp: Option<Arc<Supervisor>>,
    continue_settle: bool,
    child_delay_ms: u64,
    max_active: Option<Arc<std::sync::atomic::AtomicUsize>>,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    let mut fx = fixture(tag);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parents: Arc<Vec<Vec<u8>>> = Arc::new(parent_responses);
    let children: Arc<Vec<Vec<u8>>> = Arc::new(child_responses);
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        let parents = parents.clone();
        let children = children.clone();
        let active = active.clone();
        let max_active = max_active.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let parents = parents.clone();
            let children = children.clone();
            let active = active.clone();
            let max_active = max_active.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let n = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let cur = active.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if let Some(max) = &max_active {
                        max.fetch_max(cur, std::sync::atomic::Ordering::SeqCst);
                    }
                    if child_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(child_delay_ms)).await;
                    }
                    active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    children[n.min(children.len() - 1)].clone()
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    parents[n.min(parents.len() - 1)].clone()
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let __a0 = &mut fx;
    let __a1 = parent_prompt;
    let __a2 = base.clone();
    let __a3 = &cancel;
    let __a4 = turn_params;
    let __a5 = limits;
    let __a6 = mcp.clone();
    let __t = run_mcp_t(__a0, __a1, __a2, __a3, __a4, __a5, __a6, templates.clone());
    let outcome = __t.await.expect("no hang").expect("turn ok");
    if continue_settle {
        continue_after_settle(
            &mut fx,
            base.clone(),
            &cancel,
            limits,
            turn_params,
            templates.clone(),
            mcp.clone(),
        )
        .await;
    }
    server.abort();
    (fx, bodies, outcome)
}
pub(crate) fn child_body(seen: &[String]) -> Option<&String> {
    seen.iter().find(|b| b.contains("<active_agent"))
}
pub(crate) fn multi_tool_calls_sse(calls: &[(&str, &str, &str)]) -> String {
    let halves: Vec<(&str, &str)> = calls
        .iter()
        .map(|(_, _, args)| args.split_at(args.len() / 2))
        .collect();
    let heads: Vec<serde_json::Value> = calls
        .iter()
        .enumerate()
        .map(|(i, (id, name, _))| {
            json!({"index": i, "id": id, "type": "function", "function": {"name": name, "arguments":
    halves[i].0}})
        })
        .collect();
    let tails: Vec<serde_json::Value> = (0..calls.len())
        .map(|i| json!({"index": i, "function": {"arguments": halves[i].1}}))
        .collect();
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":heads},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":tails},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}
pub(crate) async fn run_prep_child(
    fx: &mut Fixture,
    prep: &crate::kernel::turn::turn_subagent::PreparedAgent,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> String {
    let mut no_events = |_e: TurnEvent| {};
    crate::kernel::turn::turn_subagent::run_prepared_child(
        &mut fx.store,
        prep,
        opts,
        crate::kernel::turn::turn_subagent::first_prompt(prep),
        cancel,
        &mut no_events,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .await
    .content
}
