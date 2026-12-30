//! Non-blocking completion injection at step boundaries plus the
//! poll_limit turn end (OIR-179): this module never waits for live
//! jobs — session runners own waiting and re-run wake turns, so a
//! result that settles after the last injection stays pending in
//! the jobs pending-wake table until the next turn.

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
        let job_ref = store
            .get_session(&report.job_id)
            .ok()
            .flatten()
            .and_then(|s| s.spawn_event);
        let job_status = terminal_status(report.outcome);
        if let Err(e) = store.append(
            sid,
            kind::CONTEXT,
            &payload,
            AppendOptions {
                tainted: true,
                job_ref,
                job_status: Some(job_status.to_owned()),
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

/// Maps a job outcome onto the jobs-projection terminal vocabulary.
fn terminal_status(outcome: crate::kernel::jobs::JobOutcome) -> &'static str {
    use crate::kernel::jobs::JobOutcome;
    match outcome {
        JobOutcome::Ok => "done",
        JobOutcome::Timeout => "timeout",
        JobOutcome::Killed => "killed",
        JobOutcome::Error | JobOutcome::MaxTokens => "error",
    }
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
        let text = match job.outcome {
            crate::kernel::jobs::JobOutcome::Killed => format!(
                "<bash-result job-id=\"{}\">\nkilled: {}{}\n</bash-result>",
                job.id, job.command, tail
            ),
            crate::kernel::jobs::JobOutcome::Timeout => format!(
                "<bash-result job-id=\"{}\">\ntimeout: {}{}\n</bash-result>",
                job.id, job.command, tail
            ),
            _ => format!(
                "<bash-result job-id=\"{}\">\ncompleted (exit {}): {}{}\n</bash-result>",
                job.id,
                job.exit_code.unwrap_or(-1),
                job.command,
                tail
            ),
        };
        let payload = json!({ "text": text, "source": "harness" }).to_string();
        store.append(
            sid,
            kind::BASH_JOB,
            &json!({
                "job_id": job.id,
                "command": job.command,
                "exit_code": job.exit_code,
                "outcome": crate::kernel::jobs::outcome_str(job.outcome),
            })
            .to_string(),
            AppendOptions {
                job_status: Some(terminal_status(job.outcome).to_owned()),
                job_name: job.command.lines().next().unwrap_or("").to_owned(),
                ..Default::default()
            },
        )?;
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

/// After a tool batch tripped the sliding-window process poll limit, stop
/// asking the model for another step: end the turn immediately with
/// stop_reason = poll_limit.
#[allow(clippy::too_many_arguments)]
pub(super) async fn stop_on_poll_limit(
    store: &mut Store,
    sid: &str,
    params: &TurnParams,
    hook_ctx: &hooks::HookCtx<'_>,
    setup: &TurnSetup,
    _cancel: &CancellationToken,
    steps_done: usize,
    total: Usage,
    emit_events: bool,
    on_event: &mut dyn FnMut(TurnEvent),
) -> Result<Option<TurnOutcome>, TurnError> {
    // OIR-179: do not wait for the bash job here; poll_limit ends
    // this turn now and the runner wakes a fresh turn on settle.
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
