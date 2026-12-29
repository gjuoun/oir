use super::agent_control::{kill_agent, prompt_active_error, steer_agent};
use super::agent_host::background_ack;
use super::agent_slots::AgentSlots;
use super::compact::codemode_result;
use super::entry::agent_payload;
use super::turn_subagent::{PreparedAgent, prepare_agent_call};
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
    pending_background: &mut Vec<PreparedAgent>,
    slots: &AgentSlots,
) -> Result<(), TurnError> {
    let emit_events = setup.emit_events;
    for call in calls {
        if call.name != "process" {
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
                "tool_use_id": call.id,
                "name": call.name,
                "content": "tool call skipped: turn cancelled",
                "is_error": true,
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
                            let target = req.job_id.as_deref().unwrap_or_default();
                            if let Some(msg) =
                                prompt_active_error(setup, pending_background, target)
                            {
                                agent_payload(&call.id, &call.name, msg, true)
                            } else {
                                match prepare_agent_call(
                                    store, sid, &call.id, &call.name, &input, tool_ctx, params,
                                    cancel, setup,
                                )
                                .await
                                {
                                    Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                                    Ok(prep) => {
                                        let ack = background_ack(&prep.plan);
                                        pending_background.push(prep);
                                        agent_payload(&call.id, &call.name, ack, false)
                                    }
                                }
                            }
                        }
                        Ok(req) if req.action == subagent::AgentAction::Steer => {
                            let target = req.job_id.as_deref().unwrap_or_default();
                            match steer_agent(
                                store,
                                setup,
                                sid,
                                pending_background,
                                target,
                                &req.task,
                            ) {
                                Ok(msg) => agent_payload(&call.id, &call.name, msg, false),
                                Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                            }
                        }
                        Ok(req) if req.action == subagent::AgentAction::Kill => {
                            let target = req.job_id.as_deref().unwrap_or_default();
                            match kill_agent(store, setup, sid, pending_background, target) {
                                Ok(msg) => agent_payload(&call.id, &call.name, msg, false),
                                Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                            }
                        }
                        Ok(_) => match prepare_agent_call(
                            store, sid, &call.id, &call.name, &input, tool_ctx, params, cancel,
                            setup,
                        )
                        .await
                        {
                            Err(msg) => agent_payload(&call.id, &call.name, msg, true),
                            Ok(prep) => {
                                let ack = background_ack(&prep.plan);
                                pending_background.push(prep);
                                agent_payload(&call.id, &call.name, ack, false)
                            }
                        },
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
                            pending_background,
                            slots,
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
                    "tool_use_id": call.id,
                    "name": call.name,
                    "content": format!("invalid tool arguments JSON: {}", call.arguments),
                    "is_error": true,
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
        store.append(
            sid,
            kind::TOOL_RESULT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}
