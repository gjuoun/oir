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
) -> std::result::Result<subagent::SpawnPlan, subagent::SubagentError>;

/// A prepared child spawn plus everything needed to run its turn later
/// (foreground now, background queue in the next step).
pub(super) struct PreparedAgent {
    pub(super) plan: subagent::SpawnPlan,
    pub(super) tool_ctx: ToolCtx,
    pub(super) params: TurnParams,
    pub(super) setup: TurnSetup,
    /// Steer queue of the running child (shared with its registry entry).
    pub(super) steer_handle: VecSteer,
    /// Parent turn's running-child registry (steer/kill routing).
    pub(super) registry: ChildRegistry,
}

pub(super) struct PreparedOutcome {
    pub(super) content: String,
    pub(super) is_error: bool,
    pub(super) status: String,
    pub(super) usage: Usage,
    /// Saved report file path; empty when the report was empty or unwritable.
    pub(super) report_path: String,
}

/// Cheap validation without allocating a session: spawn
/// permission (worker children cannot spawn), limits and request shape.
/// Returns the message a rejected `agent` call surfaces.
pub(super) fn validate_agent_call(
    _call_id: &str,
    input: &Value,
    setup: &TurnSetup,
) -> Result<(), String> {
    let request =
        subagent::parse_agent_request(input, &setup.templates).map_err(|e| e.to_string())?;
    if setup.subagents == Subagents::Off {
        return Err(subagent::SubagentError::Disabled.to_string());
    }
    // Only starting a new child needs spawn rights and limits; prompt
    // with `child` (continue/steer) and kill allocate no new session.
    // Spawn-rights errors win over the empty-registry error so a worker
    // child still hears that its profile may not spawn at all.
    let is_new_run = request.action == subagent::AgentAction::Prompt && request.child.is_none();
    if !is_new_run && setup.templates.is_empty() {
        return Err(subagent::SubagentError::NoSubagents.to_string());
    }
    if is_new_run {
        if !setup.can_spawn {
            // A root whose registry is empty cannot spawn because there
            // is nothing to spawn with; a worker child (depth > 0) gets
            // the profile/depth error instead.
            if setup.templates.is_empty() && setup.depth == 0 {
                return Err(subagent::SubagentError::NoSubagents.to_string());
            }
            let err = match setup.limits.check_spawn(setup.subagents, setup.depth, true) {
                Err(e) => e,
                Ok(()) => subagent::SubagentError::NotAllowedToSpawn,
            };
            return Err(err.to_string());
        }
        setup
            .limits
            .check_spawn(setup.subagents, setup.depth, true)
            .map_err(|e| e.to_string())?;
        if setup.templates.is_empty() {
            return Err(subagent::SubagentError::NoSubagents.to_string());
        }
    }
    Ok(())
}

/// Gate + limits/profile validation + prepare_spawn + child contexts.
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_agent_call(
    store: &mut Store,
    parent_sid: &str,
    call_id: &str,
    input: &Value,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
) -> Result<PreparedAgent, String> {
    let _ = cancel;
    validate_agent_call(call_id, input, setup)?;
    spawn_agent(
        store, parent_sid, call_id, input, tool_ctx, params, setup, false,
    )
    .await
}

/// Spawn the child (detached when `detached` is set: no parent
/// agent_spawn event) and build its contexts and turn params.
#[allow(clippy::too_many_arguments)]
pub(super) async fn spawn_agent(
    store: &mut Store,
    parent_sid: &str,
    call_id: &str,
    input: &Value,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    setup: &TurnSetup,
    detached: bool,
) -> Result<PreparedAgent, String> {
    let templates = setup.templates.clone();
    let parsed = subagent::parse_agent_request(input, &templates).map_err(|e| e.to_string())?;
    // Only new fork children need the parent history (assistant anchor);
    // fresh and resumed children skip reading the parent's event chain.
    let parent_head = if parsed.child.is_none() && parsed.context == subagent::Context::Fork {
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
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("agent spawn task failed: {e}"))??;
    // The child's base prompt is the parent base plus the template body
    // (the built-in general body restates the inherited worker role).
    let child_base: Arc<str> = if plan.template.prompt.trim().is_empty() {
        setup.base_system.clone()
    } else {
        Arc::from(format!(
            "{}\n\n{}",
            setup.base_system,
            plan.template.prompt.trim()
        ))
    };
    let child_setup =
        TurnSetup::worker(setup.depth + 1, setup.subagents, setup.limits, &child_base);
    let steer_handle = VecSteer::default();
    Ok(PreparedAgent {
        params: TurnParams {
            model: plan
                .template
                .model
                .clone()
                .unwrap_or_else(|| params.model.clone()),
            media_read: params.media_read.clone(),
            max_tokens: params.max_tokens,
            context_window: params.context_window,
            hooks: params.hooks.clone(),
            system_prompt: params.system_prompt.clone(),
            // Root-only: the child setup is built from base_system above.
            append_system_prompt: None,
            system_prebuilt: None,
            steer: steer_handle.source(),
        },
        tool_ctx: ToolCtx {
            cwd: plan.cwd.clone(),
            data_dir: tool_ctx.data_dir.clone(),
            session: Some(plan.child_id.clone()),
            bash_timeout_ms: tool_ctx.bash_timeout_ms,
        },
        plan,
        setup: child_setup,
        steer_handle,
        registry: setup.running.clone(),
    })
}

/// Run a prepared child's turn (fresh appends its task user event;
/// fork loops on the seeded session). Child text is suppressed.
pub(super) async fn run_prepared_child(
    store: &mut Store,
    prep: &PreparedAgent,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    on_event: &mut dyn FnMut(TurnEvent),
) -> PreparedOutcome {
    let child_cancel = cancel.child_token();
    // Register as running so the parent can steer/kill this child.
    super::agent_control::register_running(prep, &child_cancel);
    let prompt: Option<&str> =
        if !prep.plan.resumed && prep.plan.request.context == subagent::Context::Fork {
            None
        } else {
            Some(prep.plan.request.task.as_str())
        };
    let mut child_opts = opts.clone();
    if let Some(effort) = &prep.plan.template.effort {
        child_opts.effort = effort.clone();
    }
    let result = run_child_boxed(
        store,
        &prep.plan.child_id,
        prompt,
        &prep.params,
        &prep.tool_ctx,
        &child_opts,
        &child_cancel,
        &mut |_t: &str| {},
        on_event,
        prep.setup.clone(),
    )
    .await;
    super::agent_control::unregister_running(prep);
    if child_cancel.is_cancelled()
        && let Err(e) = &result
    {
        let _ = e;
        let report = store
            .head_path(&prep.plan.child_id)
            .map_or_default(|evs| subagent::last_report(&evs, &prep.plan.child_id));
        let report_path = subagent::write_report(&report).unwrap_or_default();
        return PreparedOutcome {
            content: if report.is_empty() {
                "cancelled: agent was killed".to_owned()
            } else {
                report
            },
            is_error: false,
            status: "cancelled".to_owned(),
            usage: Usage::default(),
            report_path,
        };
    }
    match result {
        Ok(outcome) => {
            let report = store
                .head_path(&prep.plan.child_id)
                .map_or_default(|evs| subagent::last_report(&evs, &prep.plan.child_id));
            let report_path = subagent::write_report(&report).unwrap_or_default();
            PreparedOutcome {
                content: if report.is_empty() {
                    "(the agent produced no report)".to_owned()
                } else {
                    report
                },
                is_error: false,
                status: outcome.stop_reason.unwrap_or_else(|| "stop".to_owned()),
                usage: outcome.usage,
                report_path,
            }
        }
        Err(e) => PreparedOutcome {
            content: format!("agent failed: {e}"),
            is_error: true,
            status: "error".to_owned(),
            usage: Usage::default(),
            report_path: String::new(),
        },
    }
}
