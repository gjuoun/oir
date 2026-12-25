use super::hooks_notice::notify_turn_end;
use super::*;
use crate::kernel::llm::StreamResult;

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_output_cut(
    store: &mut Store,
    sid: &str,
    result: &StreamResult,
    params: &TurnParams,
    setup: &TurnSetup,
    hook_ctx: &hooks::HookCtx<'_>,
    cutoffs: &mut u32,
    steps_done: usize,
    total: Usage,
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<Option<TurnOutcome>, TurnError> {
    *cutoffs += 1;
    for call in &result.tool_calls {
        let payload = json!({
            "tool_use_id": call.id,
            "name": call.name,
            "content": "not executed: the response reached the output token limit before this tool call was complete. Re-issue it; split large content across several smaller calls.",
            "is_error": true,
        })
        .to_string();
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
    if *cutoffs >= 3 || steps_done >= params.max_steps {
        let outcome = TurnOutcome {
            stop_reason: Some("max_tokens".to_owned()),
            steps: steps_done,
            usage: total,
        };
        if setup.emit_events {
            on_event(TurnEvent::TurnEnd {
                stop_reason: outcome.stop_reason.clone(),
                steps: outcome.steps,
                usage: outcome.usage,
            });
        }
        notify_turn_end(store, sid, params, hook_ctx, setup, "max_tokens").await?;
        return Ok(Some(outcome));
    }
    let note = if !result.tool_calls.is_empty() {
        "Your previous response reached the output token limit in the middle of a tool call, so none of its tool calls ran. Re-issue them in smaller steps: split large file contents across several write or edit calls."
    } else if !result.text.trim().is_empty() {
        "Your previous response was cut off by the output token limit. Continue exactly where it stopped, without repeating what you already wrote."
    } else {
        "Your previous response reached the output token limit while still reasoning, before any answer or tool call. Reason less and take one small, concrete step now."
    };
    let framed = format!("<harness-note>\n{note}\n</harness-note>");
    let payload = json!({ "text": framed, "source": "harness" }).to_string();
    store.append(sid, kind::CONTEXT, &payload, AppendOptions::default())?;
    Ok(None)
}
