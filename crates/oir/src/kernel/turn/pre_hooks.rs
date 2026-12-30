use super::hooks_notice::append_hook_notices;
use super::*;

/// Whether a user prompt was appended this turn, and if so the parent
/// event the new head must rewind to (None = the user event is a root).
#[derive(Debug, Clone, Copy)]
pub(super) enum UserParent {
    NoPrompt,
    Parent(Option<i64>),
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_pre_hooks(
    store: &mut Store,
    sid: &str,
    prompt: Option<&str>,
    user_parent: UserParent,
    params: &TurnParams,
    setup: &TurnSetup,
    hook_ctx: &hooks::HookCtx<'_>,
    had_head: bool,
    usage: Usage,
) -> Result<Option<TurnOutcome>, TurnError> {
    // Preparing hooks (oi sessionHooks -> userPrompt), before the first step.
    if setup.depth == 0
        && hooks::mark_started(sid)
        && hooks::any(&params.hooks, HookEvent::SessionStart)
    {
        let payload = json!({
            "event": "session_start",
            "session_id": sid,
            "source": if had_head { "resume" } else { "startup" },
            "cwd": hook_ctx.cwd.to_string_lossy(),
        });
        let out = hooks::run_hooks(
            &params.hooks,
            HookEvent::SessionStart,
            &payload,
            "",
            hook_ctx,
        )
        .await;
        append_hook_notices(store, sid, &out.notices)?;
        if let Some(ctx) = out.get_str("context") {
            let text = format!("<hook-context source=\"session_start\">\n{ctx}\n</hook-context>");
            let payload = json!({ "text": text, "source": "session_start" });
            store.append(
                sid,
                kind::CONTEXT,
                &payload.to_string(),
                AppendOptions::default(),
            )?;
        }
    }
    if let Some(text) = prompt.filter(|t| !t.is_empty())
        && hooks::any(&params.hooks, HookEvent::UserPrompt)
    {
        let payload = json!({
            "event": "user_prompt",
            "session_id": sid,
            "text": text,
        });
        let out =
            hooks::run_hooks(&params.hooks, HookEvent::UserPrompt, &payload, "", hook_ctx).await;
        if out.get_str("block").is_some() {
            if let UserParent::Parent(parent) = user_parent {
                store.set_head(sid, parent)?;
            }
            let outcome = TurnOutcome {
                stop_reason: Some("blocked".to_owned()),
                steps: 0,
                usage,
            };
            return Ok(Some(outcome));
        }
        append_hook_notices(store, sid, &out.notices)?;
        if let Some(ctx) = out.get_str("context") {
            let text = format!("<hook-context source=\"user_prompt\">\n{ctx}\n</hook-context>");
            let payload = json!({ "text": text, "source": "user_prompt" });
            store.append(
                sid,
                kind::CONTEXT,
                &payload.to_string(),
                AppendOptions::default(),
            )?;
        }
    }
    Ok(None)
}
