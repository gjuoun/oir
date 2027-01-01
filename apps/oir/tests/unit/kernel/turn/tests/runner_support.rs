use super::*;
pub(crate) type TurnResult = Result<Result<TurnOutcome, TurnError>, tokio::time::error::Elapsed>;
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_mcp_t(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    cancel: &CancellationToken,
    tp: &TurnParams,
    limits: Limits,
    mcp: Option<Arc<Supervisor>>,
    templates: Arc<Vec<subagent::Template>>,
) -> TurnResult {
    tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun {
                limits,
                mcp,
                templates,
                ..TurnRun::new(
                    &fx.sid,
                    Some(prompt),
                    tp,
                    &tool_ctx(&fx.dir),
                    &opts_for(&base),
                    cancel,
                )
            },
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
}
pub(crate) async fn run_default_t(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    cancel: &CancellationToken,
) -> TurnResult {
    run_mcp_t(
        fx,
        prompt,
        base,
        cancel,
        &params(),
        Limits::default(),
        None,
        test_templates(),
    )
    .await
}
pub(crate) async fn run_events_t(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    cancel: &CancellationToken,
    tp: &TurnParams,
    limits: Limits,
) -> TurnResult {
    tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun {
                limits,
                ..TurnRun::new(
                    &fx.sid,
                    Some(prompt),
                    tp,
                    &tool_ctx(&fx.dir),
                    &opts_for(&base),
                    cancel,
                )
            },
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn continue_after_settle(
    fx: &mut Fixture,
    base: String,
    cancel: &CancellationToken,
    limits: Limits,
    turn_params: &TurnParams,
    templates: Arc<Vec<subagent::Template>>,
    mcp: Option<Arc<Supervisor>>,
) {
    for _ in 0..500 {
        if !jobs::has_live_notify(&fx.sid, jobs::JobKind::Agent) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let _ = run_mcp_t(
        fx,
        "continue",
        base,
        cancel,
        turn_params,
        limits,
        mcp,
        templates,
    )
    .await;
}
pub(crate) async fn run_routed_seq_continue(
    tag: &str,
    parent_prompt: &str,
    parent_responses: Vec<Vec<u8>>,
    child_responses: Vec<Vec<u8>>,
    limits: Limits,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    run_routed_seq_full_impl(
        tag,
        parent_prompt,
        parent_responses,
        child_responses,
        limits,
        &params(),
        test_templates(),
        None,
        true,
        0,
        None,
    )
    .await
}
pub(crate) fn sse_mock(bodies: Vec<String>) -> MockServer {
    let bodies = Arc::new(bodies);
    mock_http::start(move |n| {
        let idx = (n - 1).min(bodies.len() - 1);
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &bodies[idx],
        )
    })
}
pub(crate) fn seq_mock(responses: Vec<Vec<u8>>) -> MockServer {
    let responses = Arc::new(responses);
    mock_http::start(move |n| responses[(n - 1).min(responses.len() - 1)].clone())
}
pub(crate) fn finish(
    server: &tokio::task::JoinHandle<()>,
    res: TurnResult,
    steps: usize,
) -> TurnResult {
    server.abort();
    if let Ok(Ok(outcome)) = &res {
        assert_eq!(outcome.steps, steps, "{outcome:?}");
    }
    res
}
pub(crate) fn ok(
    server: &tokio::task::JoinHandle<()>,
    res: TurnResult,
    steps: usize,
) -> TurnOutcome {
    finish(server, res, steps)
        .expect("no hang")
        .expect("turn ok")
}
pub(crate) fn bodies_len(
    bodies: &Arc<Mutex<Vec<String>>>,
    len: usize,
    msg: &str,
) -> Result<Vec<String>, String> {
    let seen = bodies.lock().map_err(|e| e.to_string())?.clone();
    assert_eq!(seen.len(), len, "{msg}: {seen:?}");
    Ok(seen)
}
pub(crate) fn seed_append(
    fx: &mut Fixture,
    kind: &str,
    payload: &str,
) -> Result<store::Event, store::StoreError> {
    fx.store
        .append(&fx.sid, kind, payload, AppendOptions::default())
}
pub(crate) async fn run_turn_text(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    cancel: &CancellationToken,
) -> (TurnResult, Vec<String>) {
    run_turn_text_p(fx, prompt, base, &params(), cancel).await
}
pub(crate) async fn run_turn_text_p(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    tp: &TurnParams,
    cancel: &CancellationToken,
) -> (TurnResult, Vec<String>) {
    run_turn_collect(fx, prompt, opts_for(&base), tp, cancel).await
}
pub(crate) async fn run_turn_quiet(
    fx: &mut Fixture,
    prompt: &str,
    base: String,
    tp: &TurnParams,
    cancel: &CancellationToken,
) -> TurnResult {
    run_turn_collect(fx, prompt, opts_for(&base), tp, cancel)
        .await
        .0
}
pub(crate) async fn run_turn_ok(
    fx: &mut Fixture,
    prompt: &str,
    base: &str,
    tp: &TurnParams,
    cancel: &CancellationToken,
) -> TurnOutcome {
    run_turn_collect(fx, prompt, opts_for(base), tp, cancel)
        .await
        .0
        .expect("turn timeout")
        .expect("turn ok")
}
pub(crate) async fn run_turn_collect(
    fx: &mut Fixture,
    prompt: &str,
    opts: StreamOptions,
    tp: &TurnParams,
    cancel: &CancellationToken,
) -> (TurnResult, Vec<String>) {
    let tctx = tool_ctx(&fx.dir);
    run_turn_collect_t(fx, prompt, opts, tp, cancel, &tctx).await
}
pub(crate) async fn run_turn_collect_t(
    fx: &mut Fixture,
    prompt: &str,
    opts: StreamOptions,
    tp: &TurnParams,
    cancel: &CancellationToken,
    tctx: &ToolCtx,
) -> (TurnResult, Vec<String>) {
    let mut texts: Vec<String> = Vec::new();
    let res = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(&fx.sid, Some(prompt), tp, tctx, &opts, cancel),
            &mut |t: &str| texts.push(t.to_owned()),
            &mut |_e: TurnEvent| {},
        ),
    )
    .await;
    (res, texts)
}
pub(crate) fn template(name: &str, description: &str, prompt: &str) -> subagent::Template {
    subagent::Template {
        name: name.to_owned(),
        description: description.to_owned(),
        model: None,
        effort: None,
        context: subagent::Context::Fresh,
        tools: None,
        prompt: prompt.to_owned(),
    }
}
pub(crate) fn payload_too_large() -> Vec<u8> {
    http_response(
        "413 Payload Too Large",
        "content-type: application/json\r\n",
        r#"{"error":{"message":"context length exceeded"}}"#,
    )
}
