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

pub(super) async fn run_with_responses(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
    limits: Limits,
    mode: Subagents,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    run_with_responses_gate(tag, responses, prompt, limits, mode).await
}

pub(super) async fn run_with_responses_gate(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
    limits: Limits,
    mode: Subagents,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    let mut fx = fixture(tag);
    let responses = Arc::new(responses);
    let (base, bodies, server) = start_mock(move |n| {
        let idx = (n - 1).min(responses.len() - 1);
        responses[idx].clone()
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            prompt,
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            limits,
            mode,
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
    server.abort();
    (fx, bodies, outcome)
}

pub(super) fn sse_resp(body: &str) -> Vec<u8> {
    http_response("200 OK", "content-type: text/event-stream\r\n", body)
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
