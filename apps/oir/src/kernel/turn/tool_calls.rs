use super::agent_control::{claim_continue, kill_agent, release_continue, steer_agent};
use super::agent_host::background_ack;
use super::compact::codemode_result;
use super::entry::agent_payload;
use super::turn_subagent::{prepare_agent_call, validate_agent_call};
use super::*;
use crate::kernel::llm::ToolCallAccum;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_tool_calls(
    store: &mut Store,
    sid: &str,
    calls: &[ToolCallAccum],
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    setup: &TurnSetup,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<(), TurnError> {
    let emit_events = setup.emit_events;
    for call in calls {
        // Outer codemode is not counted in the poll window; job-tool
        // handlers record themselves; ordinary tools record non-poll.
        if call.name != "codemode" && !crate::tools::shell::is_job_tool_name(&call.name) {
            crate::tools::shell::record_tool_call(sid, false);
        }
        if emit_events {
            on_event(TurnEvent::ToolCall {
                id: call.id.clone(),
                name: call.name.clone(),
                input: call.args().unwrap_or(Value::Null),
            });
        }
        let payload = if cancel.is_cancelled() {
            json!({
                "tool_use_id":call.id, "name":call.name,
                "content":"tool call skipped: turn cancelled", "is_error":true,
            })
            .to_string()
        } else {
            match call.args() {
                // Rule 14 (OIR-175): a subagent session rejects the
                // six agent_*/peer_* tools before any parsing.
                Some(_input)
                    if setup.depth > 0
                        && (subagent::is_agent_tool(&call.name)
                            || call.name == subagent::LEGACY_TOOL_NAME
                            || crate::kernel::peer::is_peer_tool(&call.name)) =>
                {
                    agent_payload(
                        &call.id,
                        &call.name,
                        "subagents cannot spawn subagents".to_owned(),
                        true,
                    )
                }
                Some(input)
                    if subagent::is_agent_tool(&call.name)
                        || call.name == subagent::LEGACY_TOOL_NAME =>
                {
                    match subagent::parse_agent_request_for(&call.name, &input, &setup.templates) {
                        Err(e) => agent_payload(&call.id, &call.name, e.to_string(), true),
                        Ok(req)
                            if req.action == subagent::AgentAction::Prompt
                                && req.job_id.is_some() =>
                        {
                            // B1: claim before the first await (slot).
                            let target = req.job_id.as_deref().unwrap_or_default();
                            match claim_continue(sid, target) {
                                Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                                Ok(prior) => {
                                    let claim = prior.map(|p| (target.to_owned(), p));
                                    prepare_submit_payload(
                                        store, sid, call, &input, tool_ctx, params, setup, opts,
                                        cancel, claim,
                                    )
                                    .await
                                }
                            }
                        }
                        Ok(req) if req.action == subagent::AgentAction::Steer => {
                            let target = req.job_id.as_deref().unwrap_or_default();
                            match steer_agent(store, sid, target, &req.task) {
                                Ok(msg) => agent_payload(&call.id, &call.name, msg, false),
                                Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                            }
                        }
                        Ok(req) if req.action == subagent::AgentAction::Kill => {
                            let target = req.job_id.as_deref().unwrap_or_default();
                            match kill_agent(store, sid, target) {
                                Ok(msg) => agent_payload(&call.id, &call.name, msg, false),
                                Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                            }
                        }
                        Ok(_) => {
                            prepare_submit_payload(
                                store, sid, call, &input, tool_ctx, params, setup, opts, cancel,
                                None,
                            )
                            .await
                        }
                    }
                }
                Some(input) if crate::kernel::peer::is_peer_tool(&call.name) => {
                    let out = super::peer_host::dispatch_peer(
                        store,
                        sid,
                        &tool_ctx.cwd,
                        setup,
                        &call.name,
                        &input,
                    )
                    .await;
                    agent_payload(&call.id, &call.name, out.content, out.is_error)
                }
                Some(input) => {
                    if call.name == "codemode" {
                        codemode_result(
                            store,
                            sid,
                            &call.id,
                            &input,
                            tool_ctx,
                            params,
                            setup,
                            opts,
                            cancel,
                            &codemode::Limits::default(),
                            on_event,
                        )
                        .await
                        .to_payload_json()
                    } else if !setup.allows_tool(&call.name) {
                        agent_payload(
                            &call.id,
                            &call.name,
                            format!("tool '{}' is not allowed for this subagent", call.name),
                            true,
                        )
                    } else if crate::tools::shell::is_job_tool_name(&call.name) {
                        match super::job_control::run_job_tool(store, sid, &call.name, &input).await
                        {
                            Ok(msg) => agent_payload(&call.id, &call.name, msg, false),
                            Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                        }
                    } else if mcp::is_mcp_tool_name(&call.name) {
                        dispatch::execute_mcp_tool_use(
                            &call.id,
                            &call.name,
                            &input,
                            setup.mcp.as_ref(),
                            tool_ctx,
                        )
                        .await
                        .to_payload_json()
                    } else {
                        dispatch::execute_tool_use(
                            &call.id,
                            &call.name,
                            &input,
                            tool_ctx,
                            &params.hooks,
                            cancel,
                        )
                        .await
                        .to_payload_json()
                    }
                }
                None => json!({
                    "tool_use_id":call.id, "name":call.name,
                    "content":format!("invalid tool arguments JSON: {}",call.arguments),
                    "is_error":true,
                })
                .to_string(),
            }
        };
        if emit_events {
            let parsed: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
            on_event(TurnEvent::ToolResult {
                id: call.id.clone(),
                name: call.name.clone(),
                content: parsed["content"].as_str().unwrap_or_default().to_string(),
                is_error: parsed["is_error"].as_bool().unwrap_or(false),
            });
        }
        let appended = store.append(
            sid,
            kind::TOOL_RESULT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        )?;
        if let Ok(v) = serde_json::from_str::<Value>(&payload)
            && let Some(content) = v.get("content").and_then(Value::as_str)
            && content.len() > crate::kernel::retain::RETAIN_THRESHOLD
        {
            let tool = v.get("name").and_then(Value::as_str).unwrap_or("");
            let ctx = crate::kernel::retain::RetainCtx::from(tool_ctx);
            let _ = crate::kernel::retain::materialize(tool, content, appended.id, &ctx);
        }
    }
    Ok(())
}

/// Acquire a daemon-wide slot (FIFO, cancel-interruptible), prepare the
/// child session, submit to the executor, and ack. A cancelled wait
/// creates neither a session nor a job row.
#[allow(clippy::too_many_arguments)]
async fn prepare_submit_payload(
    store: &mut Store,
    sid: &str,
    call: &ToolCallAccum,
    input: &Value,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    setup: &TurnSetup,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    claim: Option<(String, crate::kernel::jobs::JobState)>,
) -> String {
    let release = |claim: &Option<(String, crate::kernel::jobs::JobState)>| {
        if let Some((id, prior)) = claim {
            release_continue(id, Some(*prior));
        }
    };
    // L5: validate before occupying a slot, so an invalid call never
    // queues behind a full pool.
    if let Err(msg) = validate_agent_call(&call.id, &call.name, input, setup) {
        release(&claim);
        return agent_payload(&call.id, &call.name, msg, true);
    }
    let Some(permit) = super::agent_executor::acquire_slot(setup.limits.max_parallel, cancel).await
    else {
        release(&claim);
        return agent_payload(&call.id, &call.name, "cancelled".to_owned(), true);
    };
    match prepare_agent_call(
        store, sid, &call.id, &call.name, input, tool_ctx, params, cancel, setup,
    )
    .await
    {
        Err(msg) => {
            release(&claim);
            agent_payload(&call.id, &call.name, msg, true)
        }
        Ok(prep) => {
            let ack = background_ack(&prep.plan);
            let job_id = prep.plan.job_id.clone();
            let submitted =
                super::agent_executor::submit(store.clone(), sid, prep, opts, cancel, permit);
            if !submitted {
                release(&claim);
                return agent_payload(
                    &call.id,
                    &call.name,
                    format!(
                        "subagent job {job_id} is running or queued; use agent_steer with job_id {job_id} to steer it (agent_prompt continues a finished job)"
                    ),
                    true,
                );
            }
            agent_payload(&call.id, &call.name, ack, false)
        }
    }
}
