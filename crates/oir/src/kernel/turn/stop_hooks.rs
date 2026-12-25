use super::hooks_notice::append_hook_notices;
use super::*;
use crate::kernel::llm::StreamResult;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_stop_hooks(
    store: &mut Store,
    sid: &str,
    result: &StreamResult,
    params: &TurnParams,
    hook_ctx: &hooks::HookCtx<'_>,
    cancel: &CancellationToken,
    stop_continues: &mut u32,
    steps_done: usize,
) -> Result<bool, TurnError> {
    // stop hooks (oi stopHooks): a non-empty continue answer sends
    // the agent back to work, bounded by MAX_STOP_CONTINUES and the
    // step budget.
    let mut stop_continue = false;
    if result.stop_reason.as_deref() == Some("end_turn")
        && hooks::any(&params.hooks, HookEvent::Stop)
        && *stop_continues < hooks::MAX_STOP_CONTINUES
        && steps_done < params.max_steps
        && !cancel.is_cancelled()
    {
        let payload = json!({
            "event": "stop",
            "session_id": sid,
            "stop_reason": result.stop_reason.clone().unwrap_or_default(),
            "last_message": result.text.clone(),
            "stop_hook_active": *stop_continues > 0,
        });
        let out = hooks::run_hooks(&params.hooks, HookEvent::Stop, &payload, "", hook_ctx).await;
        if let Some(more) = out.get_str("continue").map(str::to_owned)
            && !cancel.is_cancelled()
        {
            *stop_continues += 1;
            append_hook_notices(store, sid, &out.notices)?;
            let text = format!(
                "<stop-hook-feedback>\n{more}\n</stop-hook-feedback>\nAddress this, then finish."
            );
            let payload = json!({ "text": text, "source": "stop" });
            store.append(
                sid,
                kind::CONTEXT,
                &payload.to_string(),
                AppendOptions::default(),
            )?;
            stop_continue = true;
        } else {
            append_hook_notices(store, sid, &out.notices)?;
        }
    }
    Ok(stop_continue)
}
