//! Steer/kill routing for subagent jobs (W-5): a job is either
//! queued in the parent turn's pending list, running (registered in the
//! shared registry when its turn starts), or finished.

use super::turn_subagent::PreparedAgent;
use super::*;

/// Register a job as running so steer/kill can reach it.
pub(super) fn register_running(prep: &PreparedAgent, cancel: &CancellationToken) {
    let mut reg = prep
        .registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.insert(
        prep.plan.job_id.clone(),
        RunningChild {
            cancel: cancel.clone(),
            steer: prep.steer_handle.clone(),
        },
    );
}

/// Remove a job from the running registry (its turn ended).
pub(super) fn unregister_running(prep: &PreparedAgent) {
    let mut reg = prep
        .registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.remove(&prep.plan.job_id);
}

fn append_steer_event(store: &mut Store, job_id: &str, text: &str) -> Result<(), String> {
    store
        .append(
            job_id,
            kind::STEER,
            &user_event_payload(text),
            AppendOptions::default(),
        )
        .map_err(|e| format!("store error: {e}"))?;
    Ok(())
}

fn check_job(store: &Store, parent_sid: &str, id: &str) -> Result<(), String> {
    let info = store
        .get_session(id)
        .map_err(|e| format!("store error: {e}"))?
        .ok_or_else(|| {
            subagent::SubagentError::UnknownJob {
                found: id.to_owned(),
            }
            .to_string()
        })?;
    if info.parent_session != parent_sid {
        return Err(subagent::SubagentError::NotAJob {
            found: id.to_owned(),
        }
        .to_string());
    }
    Ok(())
}

fn registry_get(setup: &TurnSetup, id: &str) -> Option<RunningChild> {
    let reg = setup
        .running
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.get(id).cloned()
}

/// Steering: if the job is queued, the text lands
/// as a steer event on its session (delivered when they start); if it is
/// running, the text enters its live steer queue for the next step
/// boundary. Returns `Some(ack)` when steered; `None` when the job is
/// not active, so the caller continues it via the normal prompt path
/// (which validates that the job exists and belongs to this session).
pub(super) fn steer_if_active(
    store: &mut Store,
    setup: &TurnSetup,
    pending: &[PreparedAgent],
    id: &str,
    text: &str,
) -> Result<Option<String>, String> {
    if pending.iter().any(|p| p.plan.job_id == id) {
        append_steer_event(store, id, text)?;
        return Ok(Some(format!(
            "Steered queued subagent job {id}: instruction queued; the job will see it when it starts"
        )));
    }
    if let Some(handle) = registry_get(setup, id) {
        handle.steer.push(text.to_owned());
        return Ok(Some(format!(
            "Steered running subagent job {id}: instruction sent"
        )));
    }
    Ok(None)
}

/// True when the job is queued in `pending` or registered running.
pub(super) fn job_is_active(setup: &TurnSetup, pending: &[PreparedAgent], id: &str) -> bool {
    pending.iter().any(|p| p.plan.job_id == id) || registry_get(setup, id).is_some()
}

/// Error for `agent_prompt` with a job that is still running/queued:
/// steering is the right tool for an active job.
pub(super) fn prompt_active_error(
    setup: &TurnSetup,
    pending: &[PreparedAgent],
    id: &str,
) -> Option<String> {
    job_is_active(setup, pending, id).then(|| {
        format!(
            "subagent job {id} is running or queued; use agent_steer with job_id {id} to steer it (agent_prompt continues a finished job)"
        )
    })
}

/// `agent_steer` routing: only a running/queued job can be steered;
/// an idle job must be continued with `agent_prompt` instead.
pub(super) fn steer_agent(
    store: &mut Store,
    setup: &TurnSetup,
    parent_sid: &str,
    pending: &[PreparedAgent],
    id: &str,
    text: &str,
) -> Result<String, String> {
    if let Some(msg) = steer_if_active(store, setup, pending, id, text)? {
        Ok(msg)
    } else {
        check_job(store, parent_sid, id)?;
        Err(format!(
            "subagent job {id} is not running or queued; use agent_prompt with job_id {id} to continue it"
        ))
    }
}

/// Kill one job: queued jobs are dequeued and reported cancelled;
/// running jobs get their cancel token fired (their report status
/// becomes cancelled); an idle job is an idempotent no-op. Either
/// way the job can be continued afterwards with agent_prompt.
pub(super) fn kill_agent(
    store: &mut Store,
    setup: &TurnSetup,
    parent_sid: &str,
    pending: &mut Vec<PreparedAgent>,
    id: &str,
) -> Result<String, String> {
    if let Some(pos) = pending.iter().position(|p| p.plan.job_id == id) {
        let prep = pending.remove(pos);
        let payload = subagent::report_payload(
            &prep.plan.job_id,
            &prep.plan.template.name,
            &prep.plan.template.description,
            "cancelled",
            "cancelled: subagent job was killed before it ran",
            "",
            "",
            &json!({"input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0}),
        );
        store
            .append(
                parent_sid,
                subagent::KIND_REPORT,
                &payload,
                AppendOptions {
                    tainted: true,
                    ..Default::default()
                },
            )
            .map_err(|e| format!("store error: {e}"))?;
        return Ok(format!(
            "Killed queued subagent job {id} ({}); its report status is cancelled. Continue it later with agent_prompt and job_id {id}.",
            prep.plan.template.name
        ));
    }
    if let Some(handle) = registry_get(setup, id) {
        handle.cancel.cancel();
        return Ok(format!(
            "Kill sent to running subagent job {id}; its report status will be cancelled. Continue it later with agent_prompt and job_id {id}."
        ));
    }
    check_job(store, parent_sid, id)?;
    // Idempotent: the session stays alive and can be prompted again.
    Ok(format!(
        "Subagent job {id} is already idle (not running); nothing to kill. Continue it with agent_prompt and job_id {id}."
    ))
}
