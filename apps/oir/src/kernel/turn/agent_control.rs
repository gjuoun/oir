//! Steer/kill routing for subagent jobs (W-5, OIR-176): a job is
//! queued, running, or finished in the kernel jobs registry; cross-turn
//! routing reads that registry, never a per-turn list.

use super::*;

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

fn owned_row(parent_sid: &str, id: &str) -> Option<crate::kernel::jobs::JobDetail> {
    // S2: only agent jobs are steerable/killable/continuable here; a
    // bash or peer job id must fall through to the unknown-job error.
    crate::kernel::jobs::get(id).filter(|row| {
        row.owner_sid == parent_sid && row.kind == crate::kernel::jobs::JobKind::Agent
    })
}

/// Atomically claim a finished agent job for a continue run BEFORE
/// the first await (slot wait): a concurrent continue of the same
/// job then fails instead of double-registering over the live row
/// (B1). Ok(None) = no owned agent row; the caller falls through to
/// the existing store checks for the proper error. Ok(Some(prior))
/// = claimed as Queued; release with release_continue when the run
/// aborts before submit. Err = job is running or queued.
pub(super) fn claim_continue(
    parent_sid: &str,
    id: &str,
) -> Result<Option<crate::kernel::jobs::JobState>, String> {
    use crate::kernel::jobs::ClaimOutcome;
    match crate::kernel::jobs::claim(id, parent_sid, crate::kernel::jobs::JobKind::Agent) {
        ClaimOutcome::Claimed(prior) => Ok(Some(prior)),
        ClaimOutcome::Active => Err(prompt_active_error(parent_sid, id).unwrap_or_else(|| {
            format!(
                "subagent job {id} is running or queued; use agent_steer with job_id {id} to steer it (agent_prompt continues a finished job)"
            )
        })),
        ClaimOutcome::Missing => Ok(None),
    }
}

/// Release a claim_continue claim that never reached submit.
pub(super) fn release_continue(id: &str, claim: Option<crate::kernel::jobs::JobState>) {
    if let Some(prior) = claim {
        crate::kernel::jobs::release_claim(id, prior);
    }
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

/// Error for agent_prompt with a job still running or queued: steering
/// is the right tool for an active job.
pub(super) fn prompt_active_error(parent_sid: &str, id: &str) -> Option<String> {
    let row = owned_row(parent_sid, id)?;
    matches!(row.state, crate::kernel::jobs::JobState::Queued | crate::kernel::jobs::JobState::Running)
        .then(|| {
            format!(
                "subagent job {id} is running or queued; use agent_steer with job_id {id} to steer it (agent_prompt continues a finished job)"
            )
        })
}

/// Steer routing: a queued job gets a steer event on its session
/// (delivered when it starts); a running job gets the text through its
/// registered steer handle. A finished job must be continued instead.
pub(super) fn steer_agent(
    store: &mut Store,
    parent_sid: &str,
    id: &str,
    text: &str,
) -> Result<String, String> {
    if let Some(row) = owned_row(parent_sid, id) {
        use crate::kernel::jobs::JobState;
        if row.state == JobState::Queued {
            append_steer_event(store, id, text)?;
            return Ok(format!(
                "Steered queued subagent job {id}: instruction queued; the job will see it when it starts"
            ));
        }
        if row.state == JobState::Running {
            if !crate::kernel::jobs::push_steer(id, text.to_owned()) {
                append_steer_event(store, id, text)?;
            }
            return Ok(format!(
                "Steered running subagent job {id}: instruction sent"
            ));
        }
    }
    check_job(store, parent_sid, id)?;
    Err(format!(
        "subagent job {id} is not running or queued; use agent_prompt with job_id {id} to continue it"
    ))
}

/// Inner kill used by the cascade: clear steer handle then cancel the job token.
pub(crate) fn cancel_job(id: &str) {
    crate::kernel::jobs::clear_steer(id);
    if let Some(token) = crate::kernel::jobs::mark_cancelled(id) {
        token.cancel();
    }
}

/// Kill routing: queued and running jobs get their registry cancel
/// token fired (the executor settles them cancelled and enqueues the
/// report); a finished job is an idempotent no-op.
pub(super) fn kill_agent(store: &mut Store, parent_sid: &str, id: &str) -> Result<String, String> {
    if let Some(row) = owned_row(parent_sid, id) {
        use crate::kernel::jobs::JobState;
        // S3: clear steer and cancel the parent token first, then cascade
        // into owned children and discard live stale pending.
        if matches!(row.state, JobState::Queued | JobState::Running) {
            cancel_job(id);
            crate::kernel::jobs::kill_owned_silent(id, crate::kernel::jobs::JobOutcome::Killed);
            crate::kernel::jobs::discard_live_target(id);
        }
        match row.state {
            JobState::Queued => {
                return Ok(format!(
                    "Killed queued subagent job {id}; its report status is cancelled. Continue it later with agent_prompt and job_id {id}."
                ));
            }
            JobState::Running => {
                return Ok(format!(
                    "Kill sent to running subagent job {id}; its report status will be cancelled. Continue it later with agent_prompt and job_id {id}."
                ));
            }
            JobState::Done | JobState::Cancelled => {}
        }
    }
    check_job(store, parent_sid, id)?;
    Ok(format!(
        "Subagent job {id} is already idle (not running); nothing to kill. Continue it with agent_prompt and job_id {id}."
    ))
}
