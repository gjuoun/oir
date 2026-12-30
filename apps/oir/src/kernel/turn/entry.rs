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
        store,
        sid,
        prompt,
        params,
        tool_ctx,
        opts,
        cancel,
        limits,
        subagents,
        None,
        Arc::new(subagent::default_templates()),
        Arc::new(Vec::new()),
        Arc::new(Vec::new()),
        4,
        on_text,
        on_event,
    )
    .await
}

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
    templates: Arc<Vec<subagent::Template>>,
    peer_templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
    peer_errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
    peer_max_parallel: u32,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<TurnOutcome, TurnError> {
    run_turn_with_events_mcp_opt(
        store,
        sid,
        Some(prompt),
        params,
        tool_ctx,
        opts,
        cancel,
        limits,
        subagents,
        mcp,
        templates,
        peer_templates,
        peer_errors,
        peer_max_parallel,
        on_text,
        on_event,
    )
    .await
}

/// Like `run_turn_with_events` with an MCP supervisor wired into the
/// root turn (CLI call site; the tool catalog snapshot comes from it).
#[allow(clippy::too_many_arguments)]
pub async fn run_turn_with_events_mcp_opt(
    store: &mut Store,
    sid: &str,
    prompt: Option<&str>,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: Limits,
    subagents: Subagents,
    mcp: Option<Arc<Supervisor>>,
    templates: Arc<Vec<subagent::Template>>,
    peer_templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
    peer_errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
    peer_max_parallel: u32,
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
    // the MCP catalog was attached afterwards or the template registry
    // differs from the built-in default (a prebuilt bundle prompt already
    // carries its config's registry, so it is left untouched).
    let rebuild = has_mcp || params.system_prebuilt.is_none();
    setup.set_templates(templates, rebuild);
    setup.set_peers(peer_templates, peer_errors, peer_max_parallel, rebuild);
    loop_boxed(
        store, sid, prompt, params, tool_ctx, opts, cancel, on_text, on_event, setup,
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

pub(super) fn agent_payload(
    call_id: &str,
    tool_name: &str,
    content: String,
    is_error: bool,
) -> String {
    dispatch::ToolResultPayload {
        tool_use_id: call_id.to_owned(),
        name: tool_name.to_owned(),
        content,
        is_error,
        images: Vec::new(),
        stats: crate::kernel::stats::InnerStats::default(),
    }
    .to_payload_json()
}
