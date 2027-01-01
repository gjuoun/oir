use super::*;

/// Options for one Turn: the session/prompt pair plus the root turn's
/// limits, MCP supervisor and template registries.
pub struct TurnRun<'a> {
    pub sid: &'a str,
    pub prompt: Option<&'a str>,
    pub params: &'a TurnParams,
    pub tool_ctx: &'a ToolCtx,
    pub opts: &'a StreamOptions,
    pub cancel: &'a CancellationToken,
    pub limits: Limits,
    pub subagents: Subagents,
    pub mcp: Option<Arc<Supervisor>>,
    pub templates: Arc<Vec<subagent::Template>>,
    pub peer_templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
    pub peer_errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
    pub peer_max_parallel: u32,
}

impl<'a> TurnRun<'a> {
    /// A run with the default limits, no MCP supervisor and empty template
    /// registries; override fields with struct-update syntax.
    pub fn new(
        sid: &'a str,
        prompt: Option<&'a str>,
        params: &'a TurnParams,
        tool_ctx: &'a ToolCtx,
        opts: &'a StreamOptions,
        cancel: &'a CancellationToken,
    ) -> Self {
        TurnRun {
            sid,
            prompt,
            params,
            tool_ctx,
            opts,
            cancel,
            limits: Limits::default(),
            subagents: Subagents::On,
            mcp: None,
            templates: Arc::new(subagent::default_templates()),
            peer_templates: Arc::new(Vec::new()),
            peer_errors: Arc::new(Vec::new()),
            peer_max_parallel: 4,
        }
    }
}

/// Run one Turn on an existing session. Text deltas are forwarded to
/// on_text as they arrive; observer events (text deltas, tool calls,
/// tool results, turn end) go to on_event. Root turns only emit events.
pub async fn run_turn(
    store: &mut Store,
    run: TurnRun<'_>,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<TurnOutcome, TurnError> {
    let mut setup = TurnSetup::root_with(
        run.limits,
        run.subagents,
        run.params.system_prompt.as_ref(),
        run.params.append_system_prompt.as_ref(),
        &run.tool_ctx.cwd,
        run.params.system_prebuilt.as_ref(),
    );
    let has_mcp = run.mcp.is_some();
    setup.mcp = run.mcp;
    // The root constructor already applied the section; rebuild only when
    // the MCP catalog was attached afterwards or the template registry
    // differs from the built-in default (a prebuilt bundle prompt already
    // carries its config's registry, so it is left untouched).
    let rebuild = has_mcp || run.params.system_prebuilt.is_none();
    setup.set_templates(run.templates, rebuild);
    setup.set_peers(
        run.peer_templates,
        run.peer_errors,
        run.peer_max_parallel,
        rebuild,
    );
    loop_impl(
        store,
        run.sid,
        run.prompt,
        run.params,
        run.tool_ctx,
        run.opts,
        run.cancel,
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
pub(crate) fn run_child_boxed<'a>(
    store: &'a mut Store,
    run: &'a TurnRun<'a>,
    on_text: &'a mut dyn FnMut(&str),
    on_event: &'a mut dyn FnMut(TurnEvent),
    setup: TurnSetup,
) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, TurnError>> + 'a>> {
    Box::pin(async move {
        loop_impl(
            store,
            run.sid,
            run.prompt,
            run.params,
            run.tool_ctx,
            run.opts,
            run.cancel,
            on_text,
            on_event,
            setup,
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
