use super::*;

/// Run one headless Turn on an existing session. Text deltas are
/// forwarded to on_text as they arrive.
#[allow(clippy::too_many_arguments)]
pub async fn run_turn(
    store: &mut Store,
    sid: &str,
    prompt: &str,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    on_text: &mut dyn FnMut(&str),
) -> Result<TurnOutcome, TurnError> {
    let setup = TurnSetup::root_with(
        Limits::default(),
        Subagents::On,
        params.system_prompt.as_ref(),
        params.append_system_prompt.as_ref(),
        &tool_ctx.cwd,
        params.system_prebuilt.as_ref(),
    );
    loop_boxed(
        store,
        sid,
        Some(prompt),
        params,
        tool_ctx,
        opts,
        cancel,
        on_text,
        &mut |_event: TurnEvent| {},
        setup,
    )
    .await
}

/// Run one Turn with explicit sub-agent limits/mode (CLI call site).
#[allow(clippy::too_many_arguments)]
pub async fn run_turn_with_limits(
    store: &mut Store,
    sid: &str,
    prompt: &str,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: Limits,
    subagents: Subagents,
    on_text: &mut dyn FnMut(&str),
) -> Result<TurnOutcome, TurnError> {
    let setup = TurnSetup::root_with(
        limits,
        subagents,
        params.system_prompt.as_ref(),
        params.append_system_prompt.as_ref(),
        &tool_ctx.cwd,
        params.system_prebuilt.as_ref(),
    );
    loop_boxed(
        store,
        sid,
        Some(prompt),
        params,
        tool_ctx,
        opts,
        cancel,
        on_text,
        &mut |_event: TurnEvent| {},
        setup,
    )
    .await
}

/// Run one Turn reporting observer events (text deltas, tool calls,
/// tool results, turn end) to on_event in addition to on_text.
/// Root turns only emit events.
#[allow(clippy::too_many_arguments)]
pub async fn run_turn_with_events(
    store: &mut Store,
    sid: &str,
    prompt: &str,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: Limits,
    subagents: Subagents,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<TurnOutcome, TurnError> {
    run_turn_with_events_mcp(
        store, sid, prompt, params, tool_ctx, opts, cancel, limits, subagents, None, on_text,
        on_event,
    )
    .await
}

/// Like `run_turn_with_events` with an MCP supervisor wired into the
/// root turn (CLI call site; the tool catalog snapshot comes from it).
#[allow(clippy::too_many_arguments)]
pub async fn run_turn_with_events_mcp(
    store: &mut Store,
    sid: &str,
    prompt: &str,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: Limits,
    subagents: Subagents,
    mcp: Option<Arc<Supervisor>>,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<TurnOutcome, TurnError> {
    let mut setup = TurnSetup::root_with(
        limits,
        subagents,
        params.system_prompt.as_ref(),
        params.append_system_prompt.as_ref(),
        &tool_ctx.cwd,
        params.system_prebuilt.as_ref(),
    );
    let has_mcp = mcp.is_some();
    setup.mcp = mcp;
    // The root constructor already applied the section; rebuild only when
    // the MCP catalog was attached afterwards (or a prebuilt prompt could
    // not know the catalog).
    if has_mcp {
        setup.apply_codemode_section();
    }
    loop_boxed(
        store,
        sid,
        Some(prompt),
        params,
        tool_ctx,
        opts,
        cancel,
        on_text,
        on_event,
        setup,
    )
    .await
}

/// Child entry used by the agent branch: a boxed loop so a child turn
/// can run (recursively) inside its parent's loop on the same thread.
/// prompt Some appends a user event (fresh); None loops on the seeded
/// session as-is (fork).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_child_boxed<'a>(
    store: &'a mut Store,
    sid: &'a str,
    prompt: Option<&'a str>,
    params: &'a TurnParams,
    tool_ctx: &'a ToolCtx,
    opts: &'a StreamOptions,
    cancel: &'a CancellationToken,
    on_text: &'a mut dyn FnMut(&str),
    on_event: &'a mut dyn FnMut(TurnEvent),
    setup: TurnSetup,
) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, TurnError>> + 'a>> {
    loop_boxed(
        store, sid, prompt, params, tool_ctx, opts, cancel, on_text, on_event, setup,
    )
}

#[allow(clippy::too_many_arguments)]
fn loop_boxed<'a>(
    store: &'a mut Store,
    sid: &'a str,
    prompt: Option<&'a str>,
    params: &'a TurnParams,
    tool_ctx: &'a ToolCtx,
    opts: &'a StreamOptions,
    cancel: &'a CancellationToken,
    on_text: &'a mut dyn FnMut(&str),
    on_event: &'a mut dyn FnMut(TurnEvent),
    setup: TurnSetup,
) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, TurnError>> + 'a>> {
    Box::pin(async move {
        loop_impl(
            store, sid, prompt, params, tool_ctx, opts, cancel, on_text, on_event, setup,
        )
        .await
    })
}

/// Daemon-startup warm-up for the codemode tool-call path: runs one tiny
/// codemode call through `run_tool_calls` on an in-memory store so the
/// one-time code pages / allocator arenas land in the daemon baseline
/// (OIR-73 warm baseline) instead of the first user codemode call.
pub(crate) async fn warm_codemode() {
    for _ in 0..3 {
        let Ok(mut store) = Store::open(":memory:") else {
            return;
        };
        let Ok(sid) = store.create_session("/", crate::kernel::store::SessionOptions::default())
        else {
            return;
        };
        let params = TurnParams {
            model: "warmup".to_owned(),
            media_read: std::collections::BTreeMap::new(),
            max_steps: 1,
            max_tokens: 1,
            context_window: 0,
            hooks: Arc::new(Vec::new()),
            system_prompt: None,
            append_system_prompt: None,
            system_prebuilt: None,
            steer: SteerQueue::default(),
        };
        let tool_ctx = ToolCtx::default();
        let setup = TurnSetup::root(Limits::default(), Subagents::Off, None, None, &tool_ctx.cwd);
        let opts = StreamOptions::default();
        let cancel = CancellationToken::new();
        let slots = super::agent_slots::AgentSlots::new(setup.limits.max_parallel);
        let mut pending = Vec::new();
        let calls = [crate::kernel::llm::ToolCallAccum {
            index: 0,
            id: "warm_codemode".to_owned(),
            name: "codemode".to_owned(),
            arguments: "{\"code\":\"return 0;\"}".to_owned(),
        }];
        let _ = super::tool_calls::run_tool_calls(
            &mut store,
            &sid,
            &calls,
            &params,
            &tool_ctx,
            &setup,
            &opts,
            &cancel,
            &mut |_ev: TurnEvent| {},
            &mut pending,
            &slots,
        )
        .await;
    }
    // Keep one pristine sandbox ready for the first real codemode call so
    // its runtime/context/prelude build is in the baseline, not the call.
    let _ = crate::kernel::codemode::warm().await;
}

pub(super) fn agent_payload(call_id: &str, content: String, is_error: bool) -> String {
    dispatch::ToolResultPayload {
        tool_use_id: call_id.to_owned(),
        name: subagent::TOOL_NAME.to_owned(),
        content,
        is_error,
        images: Vec::new(),
    }
    .to_payload_json()
}
