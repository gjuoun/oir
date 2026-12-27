use super::hooks_notice::notify_turn_end;
use super::turn_subagent::{PreparedAgent, run_prepared_child};
use super::*;

/// Append a `<bash-result>` context event for every completed notify job of
/// this session, resetting the process poll counter on each injection.
/// Returns true when at least one completion was injected.
pub(super) fn inject_completed(store: &mut Store, sid: &str) -> Result<bool, TurnError> {
    let mut any = crate::kernel::peer::inject_completed_peer(store, sid)?;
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
        any = true;
    }
    Ok(any)
}

/// At a turn end, wait for a running notify=true background bash job of this
/// session. Returns true when a job finished (or was killed) so the loop
/// continues and injects the <bash-result>; false when nothing is pending.
pub(super) async fn wait_background_jobs(
    sid: &str,
    cancel: &CancellationToken,
) -> Result<bool, TurnError> {
    if !crate::tools::shell::has_running_notify(sid) {
        return Ok(false);
    }
    tokio::select! {
        () = crate::tools::shell::wait_completed(sid) => Ok(true),
        () = cancel.cancelled() => Err(TurnError::Cancelled),
    }
}

/// At a turn end, wait for a running peer job of this session (mirrors
/// `wait_background_jobs` for bash). Returns true when a completed peer
/// report is ready to inject; false when no peer job is running.
pub(super) async fn wait_peer_jobs(
    sid: &str,
    cancel: &CancellationToken,
) -> Result<bool, TurnError> {
    loop {
        // Register for the wake-up before reading the state: a settle
        // landing between the check and the await would otherwise be a
        // lost wake-up (notify_waiters stores no permit).
        let notified = crate::kernel::peer::completion_notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        match crate::kernel::peer::peer_wait_state(sid) {
            crate::kernel::peer::PeerWait::Ready => return Ok(true),
            crate::kernel::peer::PeerWait::Idle => return Ok(false),
            crate::kernel::peer::PeerWait::Running => {}
        }
        tokio::select! {
            () = &mut notified => {}
            () = cancel.cancelled() => return Err(TurnError::Cancelled),
        }
    }
}

/// Drain up to `max_parallel` queued background subagent jobs at a step
/// boundary concurrently (children have `emit_events: false`, so each gets
/// its own no-op sink; no `Send` / `tokio::spawn` needed). A cancelled parent
/// marks every queued job cancelled instead. Reports append on completion.
pub(super) async fn drain_background(
    store: &mut Store,
    pending: &mut Vec<PreparedAgent>,
    parent_sid: &str,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    limits: &Limits,
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<(), TurnError> {
    if cancel.is_cancelled() {
        while !pending.is_empty() {
            let prep = pending.remove(0);
            let payload = subagent::report_payload(
                &prep.plan.job_id,
                &prep.plan.template.name,
                &prep.plan.template.description,
                "cancelled",
                "cancelled: parent turn cancelled before the job ran",
                "",
                "",
                &json!({"input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0}),
            );
            store.append(
                parent_sid,
                subagent::KIND_REPORT,
                &payload,
                AppendOptions {
                    tainted: true,
                    ..Default::default()
                },
            )?;
        }
        return Ok(());
    }
    let budget = (limits.max_parallel.max(1) as usize).min(pending.len());
    if budget == 0 {
        return Ok(());
    }
    let batch: Vec<PreparedAgent> = pending.drain(..budget).collect();
    let results = if batch.len() == 1 {
        let out = run_prepared_child(store, &batch[0], opts, cancel, on_event).await;
        vec![(0usize, out)]
    } else {
        run_batch_concurrent(store, &batch, opts, cancel).await
    };
    for (idx, out) in results {
        let prep = &batch[idx];
        let payload = subagent::report_payload(
            &prep.plan.job_id,
            &prep.plan.template.name,
            &prep.plan.template.description,
            &out.status,
            &out.content,
            "",
            &out.report_path,
            &json!({"input_tokens": out.usage.input_tokens, "output_tokens": out.usage.output_tokens, "cache_read_tokens": out.usage.cache_read_tokens, "cache_write_tokens": out.usage.cache_write_tokens}),
        );
        store.append(
            parent_sid,
            subagent::KIND_REPORT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}

/// Poll a batch of prepared children concurrently on the current task,
/// returning `(batch_index, outcome)` in completion order.
async fn run_batch_concurrent(
    store: &Store,
    batch: &[PreparedAgent],
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> Vec<(usize, super::turn_subagent::PreparedOutcome)> {
    let mut futs: Vec<_> = batch
        .iter()
        .enumerate()
        .map(|(i, prep)| {
            let mut child_store = store.clone();
            Box::pin(async move {
                let mut noop = |_e: TurnEvent| {};
                let out = run_prepared_child(&mut child_store, prep, opts, cancel, &mut noop).await;
                (i, out)
            })
        })
        .collect();
    let mut done = Vec::with_capacity(futs.len());
    std::future::poll_fn(|cx| {
        let mut i = 0;
        while i < futs.len() {
            if let std::task::Poll::Ready(item) = futs[i].as_mut().poll(cx) {
                done.push(item);
                drop(futs.swap_remove(i));
            } else {
                i += 1;
            }
        }
        if futs.is_empty() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    done
}

/// After a tool batch tripped the sliding-window process poll limit, stop
/// asking the model for another step: wait for a running notify job so the
/// loop can inject its <bash-result> and continue, or end the turn with
/// stop_reason = poll_limit.
#[allow(clippy::too_many_arguments)]
pub(super) async fn stop_on_poll_limit(
    store: &mut Store,
    sid: &str,
    params: &TurnParams,
    hook_ctx: &hooks::HookCtx<'_>,
    setup: &TurnSetup,
    cancel: &CancellationToken,
    steps_done: usize,
    total: Usage,
    emit_events: bool,
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<Option<TurnOutcome>, TurnError> {
    if wait_background_jobs(sid, cancel).await? {
        return Ok(None);
    }
    let outcome = TurnOutcome {
        stop_reason: Some("poll_limit".to_owned()),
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
    notify_turn_end(store, sid, params, hook_ctx, setup, "poll_limit").await?;
    Ok(Some(outcome))
}
