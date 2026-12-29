use super::*;
/// Body of the user template named `worker` these tests install
/// explicitly (there is no built-in template any more).
pub(super) const TEST_WORKER_PROMPT: &str = "<role>\n\nYou are a worker agent: an isolated-context subagent that completes the task you were given.\n\nWhen finished, reply with a concise report.\n\n</role>";
pub(super) fn test_templates() -> Arc<Vec<subagent::Template>> {
    Arc::new(vec![subagent::Template {
        name: "worker".to_owned(),
        description: "test worker".to_owned(),
        model: None,
        effort: None,
        context: subagent::Context::Fresh,
        tools: None,
        prompt: TEST_WORKER_PROMPT.to_owned(),
    }])
}
pub(super) fn sse_resp(body: &str) -> Vec<u8> {
    http_response("200 OK", "content-type: text/event-stream\r\n", body)
}
#[test]
fn prepared_agent_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<crate::kernel::turn::turn_subagent::PreparedAgent>();
}
pub(super) fn job_id_from_spawn(store: &Store, sid: &str) -> (String, String) {
    let events = store.head_path(sid).expect("head path");
    let spawn = events
        .iter()
        .find(|e| e.kind == "agent_spawn")
        .expect("agent_spawn");
    let payload: serde_json::Value = serde_json::from_str(&spawn.payload).expect("spawn payload");
    (
        payload["job_id"].as_str().expect("job id").to_owned(),
        spawn.id.clone(),
    )
}
pub(super) fn two_agent_calls_sse(args1: &str, args2: &str) -> String {
    let (h1, t1) = args1.split_at(args1.len() / 2);
    let (h2, t2) = args2.split_at(args2.len() / 2);
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"agent_prompt","arguments":h1}},{"index":1,"id":"call_b","type":"function","function":{"name":"agent_prompt","arguments":h2}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t1}},{"index":1,"function":{"arguments":t2}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}
/// Body-routed mock for executor tests: parent requests (no active_agent
/// marker) get the tool script first, then a final text; child requests
/// get sequential reports, optionally delayed while tracking the max
/// number of simultaneously active child requests. Routing by body makes
/// the assertions independent of parent/child request interleaving,
/// which the independent executor no longer schedules deterministically.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_routed(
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
    let mut fx = fixture(tag);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let max_active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let first_parent = Arc::new(first_parent);
    let later_parent = later_parent.to_owned();
    let reports: Arc<Vec<String>> = Arc::new(
        child_reports
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    );
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        let active = active.clone();
        let max_active = max_active.clone();
        let later_parent = later_parent.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let active = active.clone();
            let max_active = max_active.clone();
            let first_parent = first_parent.clone();
            let reports = reports.clone();
            let later_parent = later_parent.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let n = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let cur = active.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    max_active.fetch_max(cur, std::sync::atomic::Ordering::SeqCst);
                    if child_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(child_delay_ms)).await;
                    }
                    active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    let idx = n.min(reports.len() - 1);
                    sse_resp(&text_sse(&reports[idx]))
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if n == 0 {
                        (*first_parent).clone()
                    } else {
                        sse_resp(&text_sse(&later_parent))
                    }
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
            parent_prompt,
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            limits,
            Subagents::On,
            None,
            test_templates(),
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
    let _ = outcome;
    super::runner_support::continue_after_settle(
        &mut fx,
        base.clone(),
        &cancel,
        limits,
        &params(),
        test_templates(),
        None,
    )
    .await;
    server.abort();
    (fx, bodies, max_active)
}
pub(super) use super::runner_support::run_routed_seq_continue;
pub(super) fn parent_bodies(seen: &[String]) -> Vec<&String> {
    seen.iter()
        .filter(|b| !b.contains("<active_agent"))
        .collect()
}
/// Per-stream routed harness: parent requests (no active_agent marker in
/// the body) draw from parent_responses in order, child requests from
/// child_responses in order (each clamped to its last entry). Deterministic
/// under the independent executor, where parent and child requests race.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_routed_seq_full_impl(
    tag: &str,
    parent_prompt: &str,
    parent_responses: Vec<Vec<u8>>,
    child_responses: Vec<Vec<u8>>,
    limits: Limits,
    turn_params: &TurnParams,
    templates: Arc<Vec<subagent::Template>>,
    mcp: Option<Arc<Supervisor>>,
    continue_after_settle: bool,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    let mut fx = fixture(tag);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parents: Arc<Vec<Vec<u8>>> = Arc::new(parent_responses);
    let children: Arc<Vec<Vec<u8>>> = Arc::new(child_responses);
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        let parents = parents.clone();
        let children = children.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let parents = parents.clone();
            let children = children.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let n = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    children[n.min(children.len() - 1)].clone()
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    parents[n.min(parents.len() - 1)].clone()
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
            parent_prompt,
            turn_params,
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            limits,
            Subagents::On,
            mcp.clone(),
            templates.clone(),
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
    if continue_after_settle {
        super::runner_support::continue_after_settle(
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
/// First request body belonging to a child session (active_agent marker).
pub(super) fn child_body(seen: &[String]) -> Option<&String> {
    seen.iter().find(|b| b.contains("<active_agent"))
}
pub(super) fn multi_tool_calls_sse(calls: &[(&str, &str, &str)]) -> String {
    let halves: Vec<(&str, &str)> = calls
        .iter()
        .map(|(_, _, args)| args.split_at(args.len() / 2))
        .collect();
    let heads: Vec<serde_json::Value> = calls
        .iter()
        .enumerate()
        .map(|(i, (id, name, _))| {
            json!({"index": i, "id": id, "type": "function", "function": {"name": name, "arguments": halves[i].0}})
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
