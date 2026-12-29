//! Independent subagent executor (OIR-176 P1): every background job runs
//! on its own OS thread with its own current-thread runtime, gated by a
//! daemon-wide FIFO slot pool before it is submitted.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use super::turn_subagent::{PreparedAgent, PreparedOutcome, run_prepared_child};
use super::*;

fn slots_for(limit: u32) -> Arc<Semaphore> {
    static SLOTS: OnceLock<Mutex<HashMap<u32, Arc<Semaphore>>>> = OnceLock::new();
    let slots = SLOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = slots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.entry(limit.max(1))
        .or_insert_with(|| Arc::new(Semaphore::new(limit.max(1) as usize)))
        .clone()
}

/// Wait FIFO for a daemon-wide slot (shared across turns and sessions
/// with the same max_parallel). Returns the permit the executor thread
/// holds for the job lifetime; None when cancelled while waiting.
pub(super) async fn acquire_slot(
    limit: u32,
    cancel: &CancellationToken,
) -> Option<OwnedSemaphorePermit> {
    let sem = slots_for(limit);
    tokio::select! {
        permit = sem.acquire_owned() => permit.ok(),
        () = cancel.cancelled() => None,
    }
}

fn outcome_state(
    status: &str,
) -> (
    crate::kernel::jobs::JobState,
    crate::kernel::jobs::JobOutcome,
) {
    use crate::kernel::jobs::{JobOutcome, JobState};
    match status {
        "cancelled" => (JobState::Cancelled, JobOutcome::Killed),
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
    outcome: PreparedOutcome,
) {
    let (state, job_outcome) = outcome_state(&outcome.status);
    crate::kernel::jobs::transition(job_id, state);
    crate::kernel::jobs::set_outcome(job_id, job_outcome);
    crate::kernel::jobs::set_transcript(
        job_id,
        if outcome.report_path.is_empty() {
            job_id.to_owned()
        } else {
            outcome.report_path.clone()
        },
    );
    crate::kernel::jobs::enqueue_completed(crate::kernel::jobs::CompletedAgent {
        parent_sid: parent_sid.to_owned(),
        job_id: job_id.to_owned(),
        template_name: template_name.to_owned(),
        template_description: template_description.to_owned(),
        status: outcome.status,
        content: outcome.content,
        report_path: outcome.report_path,
        usage: outcome.usage,
    });
    crate::kernel::jobs::notify_completion();
}

fn cancelled_before_run() -> PreparedOutcome {
    PreparedOutcome {
        content: "cancelled: subagent job was killed before it ran".to_owned(),
        status: "cancelled".to_owned(),
        usage: Usage::default(),
        report_path: String::new(),
    }
}

fn run_blocking(
    mut store: Store,
    prep: PreparedAgent,
    opts: StreamOptions,
    token: CancellationToken,
) -> PreparedOutcome {
    let job_id = prep.plan.job_id.clone();
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            return PreparedOutcome {
                content: format!("subagent job failed: executor runtime: {e}"),
                status: "error".to_owned(),
                usage: Usage::default(),
                report_path: String::new(),
            };
        }
    };
    let local = tokio::task::LocalSet::new();
    rt.block_on(local.run_until(async move {
        if token.is_cancelled() {
            return cancelled_before_run();
        }
        let mut prep = prep;
        // Lease before the running transition: factory locks (daemon
        // Sessions) are never held across the jobs lock below.
        let lease: Option<Box<dyn SessionLease>> = match &prep.params.session_run {
            Some(factory) => match factory(&job_id, &token) {
                Ok(lease) => Some(lease),
                Err(e) => {
                    return PreparedOutcome {
                        content: format!("subagent job failed: {e}"),
                        status: "error".to_owned(),
                        usage: Usage::default(),
                        report_path: String::new(),
                    };
                }
            },
            None => None,
        };
        if token.is_cancelled()
            || !crate::kernel::jobs::transition(&job_id, crate::kernel::jobs::JobState::Running)
        {
            return cancelled_before_run();
        }
        let run_token = lease.as_ref().map_or_else(|| token.clone(), |l| l.token());
        if let Some(lease_ref) = &lease {
            prep.params.steer = lease_ref.steer_source();
        }
        let lease_holder: Arc<Mutex<Option<Box<dyn SessionLease>>>> = Arc::new(Mutex::new(lease));
        if lease_holder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
        {
            // Weak handle: the registry entry must not keep the lease
            // alive past the child turn (the local holder drops then).
            let holder = Arc::downgrade(&lease_holder);
            crate::kernel::jobs::set_steer_handle(
                &job_id,
                Arc::new(move |text: String| {
                    if let Some(holder) = holder.upgrade()
                        && let Some(lease_ref) = holder
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .as_ref()
                    {
                        lease_ref.push_steer(text);
                    }
                }),
            );
        }
        let mut noop = |_e: TurnEvent| {};
        let outcome = run_prepared_child(&mut store, &prep, &opts, &run_token, &mut noop).await;
        drop(lease_holder);
        outcome
    }))
}

/// Register the job row (queued), then run it on a fresh OS thread. The
/// caller acquired the slot permit before spawning the child session;
/// the thread holds the permit until the report is enqueued.
pub(super) fn submit(
    store: Store,
    parent_sid: &str,
    prep: PreparedAgent,
    opts: &StreamOptions,
    parent_cancel: &CancellationToken,
    permit: OwnedSemaphorePermit,
) {
    let job_id = prep.plan.job_id.clone();
    let job_token = parent_cancel.child_token();
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.clone(),
        kind: crate::kernel::jobs::JobKind::Agent,
        state: crate::kernel::jobs::JobState::Queued,
        name: String::new(),
        notify: true,
        owner_sid: parent_sid.to_owned(),
    });
    crate::kernel::jobs::set_cancel(&job_id, job_token.clone());
    let steer = prep.steer_handle.clone();
    crate::kernel::jobs::set_steer_handle(&job_id, Arc::new(move |text: String| steer.push(text)));
    let template_name = prep.plan.template.name.clone();
    let template_description = prep.plan.template.description.clone();
    let parent_sid = parent_sid.to_owned();
    let err_parent = parent_sid.clone();
    let err_job = job_id.clone();
    let err_name = template_name.clone();
    let err_desc = template_description.clone();
    let opts = opts.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("oir-agent-{job_id}"))
        .spawn(move || {
            let outcome = run_blocking(store, prep, opts, job_token);
            settle(
                &parent_sid,
                &job_id,
                &template_name,
                &template_description,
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
            PreparedOutcome {
                content: format!("subagent job failed: executor thread: {e}"),
                status: "error".to_owned(),
                usage: Usage::default(),
                report_path: String::new(),
            },
        );
    }
}
