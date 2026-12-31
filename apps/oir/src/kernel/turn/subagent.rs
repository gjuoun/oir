use std::path::Path;

use super::*;

type SpawnFn = fn(
    &mut Store,
    &str,
    &Path,
    &str,
    &Value,
    &[crate::kernel::store::Event],
    Subagents,
    u8,
    &Limits,
    &str,
    &[subagent::Template],
    Option<&subagent::ModelResolver>,
) -> std::result::Result<subagent::SpawnPlan, subagent::SubagentError>;

/// A prepared job spawn plus everything needed to run its turn later
/// (always submitted to the independent executor in the background).
pub(super) struct PreparedAgent {
    pub(super) plan: subagent::SpawnPlan,
    pub(super) tool_ctx: ToolCtx,
    pub(super) params: TurnParams,
    pub(super) setup: TurnSetup,
    /// Steer queue of the running child (shared with its jobs registry entry).
    pub(super) steer_handle: VecSteer,
    /// Optional per-job timeout in ms (registered with the job row).
    pub(super) timeout_ms: Option<u64>,
}

pub(super) struct PreparedOutcome {
    pub(super) content: String,
    pub(super) status: String,
    pub(super) usage: Usage,
    /// Saved report file path; empty when the report was empty or unwritable.
    pub(super) report_path: String,
}

/// Cheap validation without allocating a session: spawn
/// permission (worker children cannot spawn), limits and request shape.
/// Returns the message a rejected agent-tool call surfaces.
pub(super) fn validate_agent_call(
    _call_id: &str,
    tool_name: &str,
    input: &Value,
    setup: &TurnSetup,
) -> Result<(), String> {
    // Rule 14 (OIR-175): subagents cannot nest — a subagent session
    // (depth > 0) gets no agent_* tools at all, declared or called.
    if setup.depth > 0 {
        return Err("subagents cannot spawn subagents".to_owned());
    }
    // Spawn rights come first: a caller that may not start jobs (a
    // worker child, depth reached, or no templates loaded) gets the
    // rights error even if the request would also fail preset parsing.
    if !setup.can_spawn && subagent::input_starts_new_job(tool_name, input) {
        let err = match setup.limits.check_spawn(setup.subagents, setup.depth, true) {
            Err(e) => e,
            Ok(()) => subagent::SubagentError::NotAllowedToSpawn,
        };
        return Err(err.to_string());
    }
    let request = subagent::parse_agent_request_for(tool_name, input, &setup.templates)
        .map_err(|e| e.to_string())?;
    // Only starting a new job needs spawn rights and limits; prompt
    // with `job_id` (continue), steer and kill allocate no new session.
    let is_new_run = request.action == subagent::AgentAction::Prompt && request.job_id.is_none();
    if is_new_run {
        setup
            .limits
            .check_spawn(setup.subagents, setup.depth, true)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Gate + limits/profile validation + prepare_spawn + child contexts.
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_agent_call(
    store: &mut Store,
    parent_sid: &str,
    call_id: &str,
    tool_name: &str,
    input: &Value,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
) -> Result<PreparedAgent, String> {
    let _ = cancel;
    validate_agent_call(call_id, tool_name, input, setup)?;
    spawn_agent(
        store, parent_sid, call_id, tool_name, input, tool_ctx, params, setup, false,
    )
    .await
}

/// Spawn the child (detached codemode calls go through
/// `prepare_spawn_detached`, which records the parent `agent_spawn`
/// event like the normal path) and build its contexts and turn params.
#[allow(clippy::too_many_arguments)]
pub(super) async fn spawn_agent(
    store: &mut Store,
    parent_sid: &str,
    call_id: &str,
    tool_name: &str,
    input: &Value,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    setup: &TurnSetup,
    detached: bool,
) -> Result<PreparedAgent, String> {
    let templates = setup.templates.clone();
    let parsed = subagent::parse_agent_request_for(tool_name, input, &templates)
        .map_err(|e| e.to_string())?;
    if parsed.action != subagent::AgentAction::Prompt {
        return Err(format!(
            "{tool_name} does not spawn a subagent job (handled by the turn loop)"
        ));
    }
    // Only new fork children need the parent history (assistant anchor);
    // fresh and resumed children skip reading the parent's event chain.
    let parent_head = if parsed.job_id.is_none() && parsed.context == subagent::Context::Fork {
        store
            .head_path(parent_sid)
            .map_err(|e| format!("store error: {e}"))?
    } else {
        Vec::new()
    };
    let spawn: SpawnFn = if detached {
        subagent::prepare_spawn_detached
    } else {
        subagent::prepare_spawn
    };
    // prepare_spawn touches SQLite; keep it off the current_thread runtime
    // so other sessions keep running.
    let mut store_handle = store.clone();
    let parent_sid = parent_sid.to_owned();
    let cwd = tool_ctx.cwd.clone();
    let call_id = call_id.to_owned();
    let input = input.clone();
    let model = params.model.clone();
    let resolver = params.model_resolver.clone();
    let (subagents, depth, limits) = (setup.subagents, setup.depth, setup.limits);
    let plan = tokio::task::spawn_blocking(move || {
        spawn(
            &mut store_handle,
            &parent_sid,
            &cwd,
            &call_id,
            &input,
            &parent_head,
            subagents,
            depth,
            &limits,
            &model,
            &templates,
            resolver.as_ref(),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("agent spawn task failed: {e}"))??;
    // Child base prompt: parent base + <active_agent> tag + optional template body.
    let tag = format!("<active_agent name=\"{}\"/>", plan.template.name);
    let body = plan.template.prompt.trim();
    let child_base: Arc<str> = if body.is_empty() {
        Arc::from(format!("{}\n\n{tag}", setup.base_system))
    } else {
        Arc::from(format!("{}\n\n{tag}\n\n{body}", setup.base_system))
    };
    let child_ctx = setup.project_context.clone().or_else(|| {
        params
            .system_prebuilt
            .as_ref()
            .and_then(|_| project_context::section(&plan.cwd).map(Arc::from))
    });
    let allowed = plan.template.tools.as_deref().map(Arc::from);
    let child_setup = TurnSetup::worker(
        setup.depth + 1,
        setup.subagents,
        setup.limits,
        &child_base,
        setup.cwd.clone(),
        child_ctx,
        setup.mcp.clone(),
        allowed,
    );
    let steer_handle = VecSteer::default();
    // Template model (OIR-174): caps-derived limits follow the resolved
    // model; without one the child keeps the parent's
    let (max_tokens, context_window) = match &plan.resolved {
        Some(template_model) => (template_model.max_tokens, template_model.context_window),
        None => (params.max_tokens, params.context_window),
    };
    Ok(PreparedAgent {
        params: TurnParams {
            model: plan
                .template
                .model
                .clone()
                .unwrap_or_else(|| params.model.clone()),
            media_read: params.media_read.clone(),
            max_tokens,
            context_window,
            hooks: params.hooks.clone(),
            system_prompt: params.system_prompt.clone(),
            // Root-only: the child setup is built from base_system above.
            append_system_prompt: None,
            system_prebuilt: None,
            steer: steer_handle.source(),
            model_resolver: params.model_resolver.clone(),
            session_run: params.session_run.clone(),
        },
        tool_ctx: ToolCtx {
            cwd: plan.cwd.clone(),
            data_dir: tool_ctx.data_dir.clone(),
            session: Some(plan.job_id.clone()),
            bash_timeout_ms: tool_ctx.bash_timeout_ms,
        },
        plan,
        setup: child_setup,
        steer_handle,
        timeout_ms: parsed.timeout_ms,
    })
}

pub(super) use super::subagent_run::{first_prompt, run_prepared_child};
