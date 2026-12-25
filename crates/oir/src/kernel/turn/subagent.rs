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
    &Path,
    &str,
    &mut dyn FnMut(&[&str]) -> Option<String>,
) -> std::result::Result<subagent::SpawnPlan, subagent::SubagentError>;

/// A prepared child spawn plus everything needed to run its turn later
/// (foreground now, background queue in the next step).
pub(super) struct PreparedAgent {
    pub(super) plan: subagent::SpawnPlan,
    pub(super) gate: GateCtx,
    pub(super) tool_ctx: ToolCtx,
    pub(super) params: TurnParams,
    pub(super) setup: TurnSetup,
}

/// Child gate reuses the parent's GateCtx (mode, rules, config_dir,
/// home, write_roots) instead of re-reading config from disk. A child
/// whose cwd differs (worktree) adds that cwd to write_roots and moves
/// its cwd there.
pub(super) fn child_gate(parent: &GateCtx, cwd: &Path) -> GateCtx {
    let target = gate::canonical_path(&parent.cwd, &parent.home, cwd);
    let mut child = parent.clone();
    if target != parent.cwd {
        child = child.with_write_roots(std::slice::from_ref(&target));
        child.cwd = target;
    }
    child
}

pub(super) struct PreparedOutcome {
    pub(super) content: String,
    pub(super) is_error: bool,
    pub(super) status: String,
    pub(super) usage: Usage,
}

/// Cheap validation without allocating a session or worktree: gate
/// verdict, spawn permission (worker children cannot spawn), limits and
/// request shape. Returns the message a rejected `agent` call surfaces.
pub(super) fn validate_agent_call(
    call_id: &str,
    input: &Value,
    gate: &GateCtx,
    setup: &TurnSetup,
) -> Result<(), String> {
    let verdict = gate::check(gate, ToolClass::Meta, subagent::TOOL_NAME, input);
    if verdict.decision != Decision::Allow {
        let payload = dispatch::verdict_error_payload(call_id, subagent::TOOL_NAME, &verdict);
        return Err(payload.content);
    }
    if !setup.can_spawn {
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
    subagent::parse_spawn_request(input).map_err(|e| e.to_string())?;
    Ok(())
}

/// Gate + limits/profile validation + prepare_spawn + child contexts.
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_agent_call(
    store: &mut Store,
    parent_sid: &str,
    call_id: &str,
    input: &Value,
    gate: &GateCtx,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
) -> Result<PreparedAgent, String> {
    let _ = cancel;
    validate_agent_call(call_id, input, gate, setup)?;
    spawn_agent(
        store, parent_sid, call_id, input, gate, tool_ctx, params, setup, false,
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
    gate: &GateCtx,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    setup: &TurnSetup,
    detached: bool,
) -> Result<PreparedAgent, String> {
    // Only fork children need the parent history (assistant anchor); fresh
    // children skip reading/parsing the parent's event chain.
    let parent_head = if input.get("context").and_then(Value::as_str) == Some("fork") {
        store
            .head_path(parent_sid)
            .map_err(|e| format!("store error: {e}"))?
    } else {
        Vec::new()
    };
    let data_dir = tool_ctx
        .data_dir
        .clone()
        .unwrap_or_else(|| tool_ctx.cwd.clone());
    let spawn: SpawnFn = if detached {
        subagent::prepare_spawn_detached
    } else {
        subagent::prepare_spawn
    };
    // prepare_spawn may run git (worktree create) and touches SQLite; keep it
    // off the current_thread runtime so other sessions keep running.
    let mut store_handle = store.clone();
    let parent_sid = parent_sid.to_owned();
    let cwd = tool_ctx.cwd.clone();
    let call_id = call_id.to_owned();
    let input = input.clone();
    let model = params.model.clone();
    let (subagents, depth, limits) = (setup.subagents, setup.depth, setup.limits);
    let plan = tokio::task::spawn_blocking(move || {
        let mut runner = |args: &[&str]| subagent::git_runner(args);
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
            &data_dir,
            &model,
            &mut runner,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("agent spawn task failed: {e}"))??;
    let child_gate = child_gate(gate, &plan.cwd);
    let child_setup = TurnSetup::worker(
        plan.request.output_schema.as_ref(),
        setup.depth + 1,
        setup.subagents,
        setup.limits,
        &setup.base_system,
    );
    Ok(PreparedAgent {
        params: TurnParams {
            model: params.model.clone(),
            max_steps: subagent::MAX_STEPS.min(params.max_steps),
            max_tokens: params.max_tokens,
            context_window: params.context_window,
            hooks: params.hooks.clone(),
            system_prompt: params.system_prompt.clone(),
            // Root-only: the child setup is built from base_system above.
            append_system_prompt: None,
            command: None,
        },
        tool_ctx: ToolCtx {
            cwd: plan.cwd.clone(),
            data_dir: tool_ctx.data_dir.clone(),
            session: Some(plan.child_id.clone()),
            bash_timeout_ms: tool_ctx.bash_timeout_ms,
        },
        plan,
        gate: child_gate,
        setup: child_setup,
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
    let prompt: Option<&str> = if prep.plan.request.context == subagent::Context::Fork {
        None
    } else {
        Some(prep.plan.request.task.as_str())
    };
    let result = run_child_boxed(
        store,
        &prep.plan.child_id,
        prompt,
        &prep.params,
        &prep.gate,
        &prep.tool_ctx,
        opts,
        &child_cancel,
        &mut |_t: &str| {},
        on_event,
        prep.setup.clone(),
    )
    .await;
    match result {
        Ok(outcome) => {
            let report = store
                .head_path(&prep.plan.child_id)
                .map_or_default(|evs| subagent::last_report(&evs, &prep.plan.child_id));
            PreparedOutcome {
                content: if report.is_empty() {
                    "(the agent produced no report)".to_owned()
                } else {
                    report
                },
                is_error: false,
                status: outcome.stop_reason.unwrap_or_else(|| "stop".to_owned()),
                usage: outcome.usage,
            }
        }
        Err(e) => PreparedOutcome {
            content: format!("agent failed: {e}"),
            is_error: true,
            status: "error".to_owned(),
            usage: Usage::default(),
        },
    }
}
