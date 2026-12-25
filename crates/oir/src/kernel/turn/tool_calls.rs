use super::agent_host::background_ack;
use super::agent_slots::AgentSlots;
use super::compact::codemode_result;
use super::entry::agent_payload;
use super::turn_subagent::{PreparedAgent, prepare_agent_call, run_prepared_child};
use super::*;
use crate::kernel::llm::ToolCallAccum;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_tool_calls(
    store: &mut Store,
    sid: &str,
    calls: &[ToolCallAccum],
    params: &TurnParams,
    gate: &GateCtx,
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
                Some(input) if call.name == subagent::TOOL_NAME => {
                    match prepare_agent_call(
                        store, sid, &call.id, &input, gate, tool_ctx, params, cancel, setup,
                    )
                    .await
                    {
                        Err(msg) => agent_payload(&call.id, msg, true),
                        Ok(prep) if prep.plan.request.background => {
                            let ack = background_ack(&prep.plan);
                            pending_background.push(prep);
                            agent_payload(&call.id, ack, false)
                        }
                        Ok(prep) => {
                            let out =
                                run_prepared_child(store, &prep, opts, cancel, on_event).await;
                            agent_payload(&call.id, out.content, out.is_error)
                        }
                    }
                }
                Some(input) => {
                    if call.name == "codemode" {
                        codemode_result(
                            store,
                            sid,
                            &call.id,
                            &input,
                            gate,
                            tool_ctx,
                            params,
                            setup,
                            opts,
                            cancel,
                            pending_background,
                            slots,
                            &codemode::Limits::default(),
                        )
                        .await
                        .to_payload_json()
                    } else if mcp::is_mcp_tool_name(&call.name)
                        || mcp::is_resource_tool_name(&call.name)
                    {
                        dispatch::execute_mcp_tool_use(
                            &call.id,
                            &call.name,
                            &input,
                            gate,
                            setup.mcp.as_ref(),
                        )
                        .await
                        .to_payload_json()
                    } else {
                        dispatch::execute_tool_use(
                            &call.id,
                            &call.name,
                            &input,
                            gate,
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
