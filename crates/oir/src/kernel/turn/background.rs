use super::hooks_notice::notify_turn_end;
use super::*;

/// Append a `<agent-result>` context event for every completed subagent
/// job of this session (reports are enqueued by the independent
/// executor; see agent_executor). Returns true when at least one landed.
fn inject_completed_agent(store: &mut Store, sid: &str) -> Result<bool, TurnError> {
    let done = crate::kernel::jobs::take_completed(sid);
    if done.is_empty() {
        return Ok(false);
    }
    let mut iter = done.into_iter();
    while let Some(report) = iter.next() {
        let text = crate::kernel::jobs::result_text(
            crate::kernel::jobs::JobKind::Agent,
            &report.job_id,
            &report.name,
            report.outcome,
            &report.content,
        );
        let payload = json!({
            "text": text,
            "source": "harness",
            "job_id": report.job_id,
            "name": report.name,
            "outcome": crate::kernel::jobs::outcome_str(report.outcome),
            "path": report.report_path,
            "usage": {"input_tokens": report.usage.input_tokens, "output_tokens": report.usage.output_tokens, "cache_read_tokens": report.usage.cache_read_tokens, "cache_write_tokens": report.usage.cache_write_tokens},
        })
        .to_string();
        // L3: on append failure the not-yet-injected reports go back
        // to the front of the completed queue for a later retry.
        if let Err(e) = store.append(
            sid,
            kind::CONTEXT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        ) {
            let mut rest = vec![report];
            rest.extend(iter);
            crate::kernel::jobs::prepend_completed(rest);
            return Err(e.into());
        }
    }
    Ok(true)
}

/// Append a <bash-result> context event for every completed notify job of
/// this session, resetting the process poll counter on each injection.
/// Returns true when at least one completion was injected.
pub(super) fn inject_completed(store: &mut Store, sid: &str) -> Result<bool, TurnError> {
    let mut any = inject_completed_agent(store, sid)?;
    any |= crate::kernel::peer::inject_completed_peer(store, sid)?;
    for job in crate::tools::shell::take_completed(Some(sid)) {
        let tail = if job.tail.is_empty() {
            String::new()
        } else {
            format!("\n{}", crate::kernel::jobs::escape_body(&job.tail))
        };
        let text = if job.status_label == "killed" {
            format!(
                "<bash-result job-id=\"{}\">\nkilled: {}{}\n</bash-result>",
                job.id, job.command, tail
            )
        } else {
            format!(
                "<bash-result job-id=\"{}\">\ncompleted (exit {}): {}{}\n</bash-result>",
                job.id,
                job.exit_code.unwrap_or(-1),
                job.command,
                tail
            )
        };
        let payload = json!({ "text": text, "source": "harness" }).to_string();
        store.append(
            sid,
            kind::CONTEXT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        )?;
        crate::tools::shell::reset_poll_count(sid);
        any = true;
    }
    Ok(any)
}

/// Step-boundary drain (S1, old drain_background semantics restored):
/// wait until NO notify agent job of this session is queued/running,
/// so staggered completions batch into one injection and one next
/// model request instead of one request per finished job. Returns
/// true when a completed report is ready to inject.
pub(super) async fn drain_agent_jobs(
    sid: &str,
    cancel: &CancellationToken,
) -> Result<bool, TurnError> {
    loop {
        let notified = crate::kernel::jobs::completion_notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !crate::kernel::jobs::has_live_notify(sid, crate::kernel::jobs::JobKind::Agent) {
            return Ok(
                crate::kernel::jobs::wait_state(sid, crate::kernel::jobs::JobKind::Agent)
                    == crate::kernel::jobs::WaitState::Ready,
            );
        }
        tokio::select! {
            () = &mut notified => {}
            () = cancel.cancelled() => return Err(TurnError::Cancelled),
        }
    }
}

/// At a turn end (and at the turn-end branch), wait for a running notify
/// subagent job of this session. Returns true when a completed report is
/// ready to inject; false when no agent job is pending.
pub(super) async fn wait_agent_jobs(
    sid: &str,
    cancel: &CancellationToken,
) -> Result<bool, TurnError> {
    loop {
        let notified = crate::kernel::jobs::completion_notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        match crate::kernel::jobs::wait_state(sid, crate::kernel::jobs::JobKind::Agent) {
            crate::kernel::jobs::WaitState::Ready => return Ok(true),
            crate::kernel::jobs::WaitState::Idle => return Ok(false),
            crate::kernel::jobs::WaitState::Running => {}
        }
        tokio::select! {
            () = &mut notified => {}
            () = cancel.cancelled() => return Err(TurnError::Cancelled),
        }
    }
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
/// wait_background_jobs for bash). Returns true when a completed peer
/// report is ready to inject; false when no peer job is running.
pub(super) async fn wait_peer_jobs(
    sid: &str,
    cancel: &CancellationToken,
) -> Result<bool, TurnError> {
    loop {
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
