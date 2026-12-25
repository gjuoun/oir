use super::*;

/// Appends hook notices as context events the model can see (source
/// "hook-notice") so they are not silently lost.
pub(super) fn append_hook_notices(
    store: &mut Store,
    sid: &str,
    notices: &[String],
) -> Result<(), TurnError> {
    for notice in notices {
        let text = format!("<hook-notice>\n{notice}\n</hook-notice>");
        let payload = json!({ "text": text, "source": "hook-notice" });
        store.append(
            sid,
            kind::CONTEXT,
            &payload.to_string(),
            AppendOptions::default(),
        )?;
    }
    Ok(())
}

/// Root turns fire notification kind "turn_end" when they finish (oi
/// Turn.finish); the answer is discarded and notices surface as context.
pub(super) async fn notify_turn_end(
    store: &mut Store,
    sid: &str,
    params: &TurnParams,
    hook_ctx: &hooks::HookCtx<'_>,
    setup: &TurnSetup,
    stop_reason: &str,
) -> Result<(), TurnError> {
    if setup.depth != 0 {
        return Ok(());
    }
    let out = hooks::notify(&params.hooks, "turn_end", stop_reason, hook_ctx).await;
    append_hook_notices(store, sid, &out.notices)
}
