//! Independent subagent executor (OIR-176 P1): every background job runs
//! on its own OS thread with its own current-thread runtime, gated by a
//! daemon-wide FIFO slot pool before it is submitted.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

use super::turn_subagent::{PreparedAgent, PreparedOutcome, run_prepared_child};
use super::*;

pub(super) use super::agent_slots::{SlotPermit, acquire_slot};
pub(super) use super::agent_submit::submit;

fn cancelled_before_run(timed_out: &AtomicBool) -> PreparedOutcome {
    if timed_out.load(Ordering::SeqCst) {
        return PreparedOutcome {
            content: "timeout: subagent job timed out before it ran".to_owned(),
            status: "timeout".to_owned(),
            usage: Usage::default(),
            report_path: String::new(),
        };
    }
    PreparedOutcome {
        content: "cancelled: subagent job was killed before it ran".to_owned(),
        status: "cancelled".to_owned(),
        usage: Usage::default(),
        report_path: String::new(),
    }
}

fn cancel_status(timed_out: &AtomicBool) -> &'static str {
    if timed_out.load(Ordering::SeqCst) {
        "timeout"
    } else {
        "cancelled"
    }
}

pub(super) fn run_blocking(
    mut store: Store,
    prep: PreparedAgent,
    opts: StreamOptions,
    token: CancellationToken,
    timed_out: Arc<AtomicBool>,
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
            return cancelled_before_run(&timed_out);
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
        let lease_changed = lease_holder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .and_then(|l| l.steer_changed());
        // L4: steer handles swapped before the Running transition, so
        // a steer arriving in between reaches the live child source
        // instead of the discarded VecSteer.
        if token.is_cancelled()
            || !crate::kernel::jobs::transition(&job_id, crate::kernel::jobs::JobState::Running)
        {
            return cancelled_before_run(&timed_out);
        }
        let mut noop = |_e: TurnEvent| {};
        let child_sid = prep.plan.job_id.clone();
        let first_prompt = super::turn_subagent::first_prompt(&prep);
        let mut total_usage = Usage::default();
        let mut first = true;
        // Runner loop (OIR-179 Step 5): hold prep/opts/lease across
        // wake rounds; prompt=None after the first round.
        let outcome = 'rounds: loop {
            let prompt = if first { first_prompt } else { None };
            first = false;
            let mut round = run_prepared_child(
                &mut store, &prep, &opts, prompt, &run_token, &mut noop, &timed_out,
            )
            .await;
            total_usage += round.usage;
            round.usage = total_usage;
            if matches!(round.status.as_str(), "error" | "cancelled" | "timeout") {
                break round;
            }
            'sample: loop {
                // B5: enable both notifies BEFORE the single wake
                // sample, so a settle or steer landing between the
                // sample and the wait re-fires instead of being lost.
                let notified = crate::kernel::jobs::completion_notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                let changed_arc = prep
                    .params
                    .steer
                    .changed()
                    .or_else(|| lease_changed.clone());
                let mut steer_n = changed_arc.as_ref().map(|n| Box::pin(n.notified()));
                if let Some(f) = steer_n.as_mut() {
                    f.as_mut().enable();
                }
                // B4: a cancel noticed while waiting for live jobs
                // settles as cancelled, never as the prior round's
                // Done/Ok (usage and report are preserved).
                if run_token.is_cancelled() {
                    round.status = cancel_status(&timed_out).to_owned();
                    break 'rounds round;
                }
                match crate::kernel::jobs::wake_state(&child_sid) {
                    crate::kernel::jobs::WakeCheck::PendingWake => {
                        continue 'rounds;
                    }
                    crate::kernel::jobs::WakeCheck::LiveJobs => {
                        if prep.params.steer.peek_len() > 0 {
                            continue 'rounds;
                        }
                    }
                    crate::kernel::jobs::WakeCheck::Quiescent => {
                        if prep.params.steer.peek_len() > 0 {
                            continue 'rounds;
                        }
                        // B5: release the lease only after its
                        // atomic Sessions -> jobs confirm that no
                        // steer landed after this sample.
                        // N1: on release, take the lease out under this
                        // same holder lock and clear the jobs steer
                        // handle before unlocking, so a racing
                        // push_steer either landed before
                        // release_if_idle (blocking the release) or
                        // finds no lease/handle afterwards and the
                        // steer persists via the agent_steer fallback.
                        let mut released_lease = None;
                        let release = {
                            let mut holder = lease_holder
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            match holder.as_ref() {
                                Some(l) if l.release_if_idle() => {
                                    crate::kernel::jobs::clear_steer(&job_id);
                                    released_lease = holder.take();
                                    true
                                }
                                Some(_) => false,
                                None => true,
                            }
                        };
                        if release {
                            // Drop after the holder lock is released:
                            // the lease drop re-locks Sessions.
                            drop(released_lease.take());
                            break 'rounds round;
                        }
                        continue 'sample;
                    }
                }
                let steer_wait = async {
                    match steer_n.as_mut() {
                        Some(f) => f.as_mut().await,
                        None => std::future::pending::<()>().await,
                    }
                };
                let woke = tokio::select! {
                    () = &mut notified => true,
                    () = steer_wait => true,
                    () = run_token.cancelled() => false,
                };
                if !woke {
                    round.status = cancel_status(&timed_out).to_owned();
                    break 'rounds round;
                }
            }
        };
        drop(lease_holder);
        outcome
    }))
}
