//! Subagent job submission (split from agent_executor for the
//! 300-line gate): register the row, stamp the wake token, spawn
//! the executor thread, settle its report.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use super::agent_executor::{SlotPermit, run_blocking};
use super::turn_subagent::{PreparedAgent, PreparedOutcome};
use crate::kernel::llm::{StreamOptions, Usage};
use crate::kernel::store::Store;

fn outcome_state(
    status: &str,
) -> (
    crate::kernel::jobs::JobState,
    crate::kernel::jobs::JobOutcome,
) {
    use crate::kernel::jobs::{JobOutcome, JobState};
    match status {
        "cancelled" => (JobState::Cancelled, JobOutcome::Killed),
        "timeout" => (JobState::Cancelled, JobOutcome::Timeout),
        "error" => (JobState::Done, JobOutcome::Error),
        "max_tokens" => (JobState::Done, JobOutcome::MaxTokens),
        _ => (JobState::Done, JobOutcome::Ok),
    }
}

fn settle(
    parent_sid: &str,
    job_id: &str,
    template_name: &str,
    template_description: &str,
    job_name: &str,
    settle_token: &CancellationToken,
    outcome: PreparedOutcome,
) {
    // Rule 8: reclaim any live jobs the child session owns before the
    // parent report is enqueued (the child row itself stays with parent).
    crate::kernel::jobs::kill_owned_silent(job_id, crate::kernel::jobs::JobOutcome::Killed);
    // S1: sample the wake stamp only AFTER the potentially slow child
    // teardown so a stop/disconnect race cannot leak a stale wake.
    let wake = !settle_token.is_cancelled() && !crate::kernel::jobs::owner_stopped(parent_sid);
    let (state, job_outcome) = outcome_state(&outcome.status);
    let transcript = job_id.to_owned();
    // B2: terminal transition + outcome + transcript + report enqueue
    // in one registry lock (see jobs::settle_agent).
    crate::kernel::jobs::settle_agent(
        job_id,
        state,
        job_outcome,
        transcript,
        crate::kernel::jobs::CompletedAgent {
            parent_sid: parent_sid.to_owned(),
            job_id: job_id.to_owned(),
            template_name: template_name.to_owned(),
            template_description: template_description.to_owned(),
            status: outcome.status,
            name: job_name.to_owned(),
            outcome: job_outcome,
            content: outcome.content,
            report_path: outcome.report_path,
            usage: outcome.usage,
            wake,
        },
    );
    crate::kernel::jobs::notify_completion();
}

/// Sleep until the deadline snapshot, then mark timeout and cancel the
/// job token. Self-exits when the row is terminal or a newer claim moved
/// the deadline (never trusts the row at wake beyond the snapshot check).
fn spawn_timeout_watcher(
    id: String,
    owner_sid: String,
    token: CancellationToken,
    timed_out: Arc<AtomicBool>,
    deadline: Instant,
) {
    std::thread::spawn(move || {
        let live = |id: &str| {
            matches!(
                crate::kernel::jobs::get(id).map(|d| d.state),
                Some(
                    crate::kernel::jobs::JobState::Queued | crate::kernel::jobs::JobState::Running
                )
            )
        };
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            std::thread::sleep((deadline - now).min(Duration::from_millis(50)));
            if token.is_cancelled()
                || !live(&id)
                || crate::kernel::jobs::deadline_of(&id) != Some(deadline)
            {
                return;
            }
        }
        if token.is_cancelled()
            || !live(&id)
            || crate::kernel::jobs::deadline_of(&id) != Some(deadline)
        {
            return;
        }
        // S1/B5: claim timeout atomically (cancelled/deadline checked under
        // the jobs lock), then cancel token and cascade-kill owned jobs.
        if !crate::kernel::jobs::claim_timeout(&id, &owner_sid, deadline, &timed_out) {
            return;
        }
        token.cancel();
        crate::kernel::jobs::kill_owned_silent(&id, crate::kernel::jobs::JobOutcome::Timeout);
        crate::kernel::jobs::discard_completed_if_live(&id);
        crate::kernel::peer::discard_completed_if_live(&id);
    });
}

/// Register the job row (queued) and run it on a fresh OS thread.
/// The caller acquired the slot permit before spawning the child
/// session; the thread holds the permit until the report is enqueued.
/// Returns false without spawning when a live row for this job
/// already exists and was not claimed for this continue (B1): the
/// live row is never covered. A claimed row is adopted in place.
pub(super) fn submit(
    store: Store,
    parent_sid: &str,
    prep: PreparedAgent,
    opts: &StreamOptions,
    parent_cancel: &CancellationToken,
    permit: SlotPermit,
) -> bool {
    let job_id = prep.plan.job_id.clone();
    let job_token = parent_cancel.child_token();
    let timeout_ms = prep.timeout_ms;
    let registered = crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.clone(),
        kind: crate::kernel::jobs::JobKind::Agent,
        state: crate::kernel::jobs::JobState::Queued,
        name: prep.plan.name.clone(),
        notify: true,
        owner_sid: parent_sid.to_owned(),
        timeout_ms,
    });
    if !registered && !crate::kernel::jobs::take_claim(&job_id) {
        return false;
    }
    crate::kernel::jobs::set_timeout_ms(&job_id, parent_sid, timeout_ms);
    crate::kernel::jobs::set_cancel(&job_id, job_token.clone());
    let timed_out = Arc::new(AtomicBool::new(false));
    if let Some(deadline) = crate::kernel::jobs::deadline_of(&job_id) {
        spawn_timeout_watcher(
            job_id.clone(),
            parent_sid.to_owned(),
            job_token.clone(),
            timed_out.clone(),
            deadline,
        );
    }
    let steer = prep.steer_handle.clone();
    crate::kernel::jobs::set_steer_handle(&job_id, Arc::new(move |text: String| steer.push(text)));
    let template_name = prep.plan.template.name.clone();
    let template_description = prep.plan.template.description.clone();
    let job_name = prep.plan.name.clone();
    let parent_sid = parent_sid.to_owned();
    let err_parent = parent_sid.clone();
    let err_job = job_id.clone();
    let err_name = template_name.clone();
    let err_desc = template_description.clone();
    let err_job_name = job_name.clone();
    let opts = opts.clone();
    // B3: the wake stamp checks the PARENT token, not job_token:
    // agent_kill/job_kill cancel job_token (child only) and must
    // still wake the parent; only the parent's own stop suppresses.
    let settle_token = parent_cancel.clone();
    let err_token = parent_cancel.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("oir-agent-{job_id}"))
        .spawn(move || {
            let outcome = run_blocking(store, prep, opts, job_token, timed_out);
            settle(
                &parent_sid,
                &job_id,
                &template_name,
                &template_description,
                &job_name,
                &settle_token,
                outcome,
            );
            drop(permit);
        });
    if let Err(e) = spawned {
        settle(
            &err_parent,
            &err_job,
            &err_name,
            &err_desc,
            &err_job_name,
            &err_token,
            PreparedOutcome {
                content: format!("subagent job failed: executor thread: {e}"),
                status: "error".to_owned(),
                usage: Usage::default(),
                report_path: String::new(),
            },
        );
    }
    true
}
