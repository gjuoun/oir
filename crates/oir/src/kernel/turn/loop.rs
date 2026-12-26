use super::agent_slots::AgentSlots;
use super::background::{drain_background, stop_on_poll_limit, wait_background_jobs};
use super::hooks_notice::notify_turn_end;
use super::output_cut::handle_output_cut;
use super::pre_hooks::run_pre_hooks;
use super::setup::tokens;
use super::step::run_step;
use super::stop_hooks::run_stop_hooks;
use super::tool_calls::run_tool_calls;
use super::turn_subagent::PreparedAgent;
use super::*;

/// Appends any pending steer messages as steer events (rendered as user
/// messages), returning whether at least one was injected.
fn apply_steer(store: &mut Store, sid: &str, params: &TurnParams) -> Result<bool, TurnError> {
    let pending = params.steer.take();
    let any = !pending.is_empty();
    for text in pending {
        store.append(
            sid,
            kind::STEER,
            &user_event_payload(&text),
            AppendOptions::default(),
        )?;
    }
    Ok(any)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn loop_impl(
    store: &mut Store,
    sid: &str,
    prompt: Option<&str>,
    params: &TurnParams,
    tool_ctx: &ToolCtx,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
    setup: TurnSetup,
) -> Result<TurnOutcome, TurnError> {
    let had_head = !store.head_path(sid)?.is_empty();
    let mut user_parent: Option<String> = None;
    if let Some(prompt) = prompt {
        let user_event = store.append(
            sid,
            kind::USER,
            &user_event_payload(prompt),
            AppendOptions::default(),
        )?;
        user_parent = Some(user_event.parent_id);
    }
    let mut total = Usage::default();
    let mut overflows: u32 = 0;
    let mut cutoffs: u32 = 0;
    let mut stop_continues: u32 = 0;
    let mut pending_background: Vec<PreparedAgent> = Vec::new();
    // One FIFO slot pool per turn for codemode inner foreground agents.
    let slots = AgentSlots::new(setup.limits.max_parallel);
    let emit_events = setup.emit_events;
    let hook_ctx = hooks::HookCtx {
        cwd: &tool_ctx.cwd,
        session_id: sid,
        cancel,
    };
    if let Some(outcome) = run_pre_hooks(
        store,
        sid,
        prompt,
        user_parent.as_deref(),
        params,
        &setup,
        &hook_ctx,
        had_head,
        total,
    )
    .await?
    {
        if emit_events {
            on_event(TurnEvent::TurnEnd {
                stop_reason: outcome.stop_reason.clone(),
                steps: outcome.steps,
                usage: outcome.usage,
            });
        }
        let _ = hooks::notify(&params.hooks, "turn_end", "blocked", &hook_ctx).await;
        return Ok(outcome);
    }
    crate::tools::shell::reset_poll_count(sid);
    for step in 0..params.max_steps {
        apply_steer(store, sid, params)?;
        drain_background(
            store,
            &mut pending_background,
            sid,
            opts,
            cancel,
            &setup.limits,
            on_event,
        )
        .await?;
        for job in crate::tools::shell::take_completed(Some(sid)) {
            let text = if job.status_label == "killed" {
                format!(
                    "<bash-result job-id=\"{}\">\nkilled: {}\n</bash-result>",
                    job.id, job.command
                )
            } else {
                format!(
                    "<bash-result job-id=\"{}\">\ncompleted (exit {}): {}\n</bash-result>",
                    job.id,
                    job.exit_code.unwrap_or(-1),
                    job.command
                )
            };
            let payload = json!({ "text": text, "source": "harness" }).to_string();
            store.append(sid, kind::CONTEXT, &payload, AppendOptions::default())?;
            crate::tools::shell::reset_poll_count(sid);
        }
        if cancel.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        let result = run_step(
            store,
            sid,
            params,
            &setup,
            opts,
            cancel,
            on_text,
            on_event,
            &mut total,
            &mut overflows,
        )
        .await?;
        total += result.usage;
        store.append(
            sid,
            kind::ASSISTANT,
            &agent::assistant_payload(&result),
            AppendOptions {
                tokens_in: tokens(result.usage.input_tokens),
                tokens_out: tokens(result.usage.output_tokens),
                ..Default::default()
            },
        )?;
        let cut_off = result.stop_reason.as_deref() == Some("max_tokens");
        let steps_done = step + 1;
        if cut_off {
            if let Some(outcome) = handle_output_cut(
                store,
                sid,
                &result,
                params,
                &setup,
                &hook_ctx,
                &mut cutoffs,
                steps_done,
                total,
                on_event,
            )
            .await?
            {
                return Ok(outcome);
            }
            continue;
        }
        cutoffs = 0;
        if result.tool_calls.is_empty() {
            if apply_steer(store, sid, params)? {
                continue;
            }
            if run_stop_hooks(
                store,
                sid,
                &result,
                params,
                &hook_ctx,
                cancel,
                &mut stop_continues,
                steps_done,
            )
            .await?
            {
                continue;
            }
            drain_background(
                store,
                &mut pending_background,
                sid,
                opts,
                cancel,
                &setup.limits,
                on_event,
            )
            .await?;
            if wait_background_jobs(sid, cancel).await? {
                continue;
            }
            let outcome = TurnOutcome {
                stop_reason: result.stop_reason.clone(),
                steps: steps_done,
                usage: total,
            };
            if emit_events {
                on_event(TurnEvent::TurnEnd {
                    stop_reason: outcome.stop_reason.clone(),
                    steps: outcome.steps,
                    usage: outcome.usage,
                });
            }
            let stop_reason = outcome.stop_reason.clone().unwrap_or_default();
            notify_turn_end(store, sid, params, &hook_ctx, &setup, &stop_reason).await?;
            return Ok(outcome);
        }
        run_tool_calls(
            store,
            sid,
            &result.tool_calls,
            params,
            tool_ctx,
            &setup,
            opts,
            cancel,
            on_event,
            &mut pending_background,
            &slots,
        )
        .await?;
        if crate::tools::shell::poll_limit_hit(sid)
            && crate::tools::shell::has_running_notify(sid)
            && let Some(outcome) = stop_on_poll_limit(
                store,
                sid,
                params,
                &hook_ctx,
                &setup,
                cancel,
                steps_done,
                total,
                emit_events,
                on_event,
            )
            .await?
        {
            return Ok(outcome);
        }
    }
    drain_background(
        store,
        &mut pending_background,
        sid,
        opts,
        cancel,
        &setup.limits,
        on_event,
    )
    .await?;
    let outcome = TurnOutcome {
        stop_reason: Some("max_steps".to_owned()),
        steps: params.max_steps,
        usage: total,
    };
    if emit_events {
        on_event(TurnEvent::TurnEnd {
            stop_reason: outcome.stop_reason.clone(),
            steps: outcome.steps,
            usage: outcome.usage,
        });
    }
    notify_turn_end(store, sid, params, &hook_ctx, &setup, "max_steps").await?;
    Ok(outcome)
}
