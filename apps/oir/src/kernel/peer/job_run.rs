//! Peer job turn loop: runs one background peer turn at a time and
//! hands the session back to the registry when idle.

use tokio_util::sync::CancellationToken;

use super::job::{
    CompletedPeer, lock_registry, mirror_cancelled, mirror_registered, mirror_settled,
    peer_outcome, push_completed, transcript_path_for,
};
use super::job_guard::{Frozen, SettleGuard, zero_usage};
use super::job_ops::{append_peer_events, append_turn_record};
use super::job_report::notify_completion;
use super::session::PeerSession;
use crate::kernel::store::Store;

/// Spawn the detached turn loop for one peer job.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_turn(
    store: Store,
    job_id: String,
    peer: String,
    name: String,
    parent_sid: String,
    session: PeerSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    mirror_registered(&job_id, &parent_sid, &name);
    tokio::spawn(async move {
        run_turns(
            store,
            job_id,
            peer,
            name,
            parent_sid,
            session,
            first_task,
            first_cancel,
        )
        .await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn run_turns(
    store: Store,
    job_id: String,
    peer: String,
    name: String,
    parent_sid: String,
    session: PeerSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    let mut guard = SettleGuard {
        job_id: job_id.clone(),
        peer: peer.clone(),
        name: name.clone(),
        parent_sid: parent_sid.clone(),
        armed: true,
    };
    let mut session_opt = Some(session);
    let mut first_cancel = Some(first_cancel);
    let mut task = first_task;
    loop {
        let Some(mut session) = session_opt.take() else {
            break;
        };
        // Take the turn's cancel token under the registry lock and check
        // the shutdown generation in the same critical section. The next
        // token is pre-registered when the previous turn queues it, so
        // entry.cancel stays Some for the whole running lifetime and a
        // peer_kill landing between turns still cancels the next one.
        let mut stale = false;
        let mut stale_watcher = None;
        let cancel = {
            let mut reg = lock_registry();
            let generation = reg.generation;
            match reg.jobs.get_mut(&job_id) {
                Some(entry) if entry.generation == generation => {
                    if entry.cancel.is_none() {
                        entry.cancel = Some(first_cancel.take().unwrap_or_default());
                    }
                    entry.cancel.clone().unwrap_or_default()
                }
                Some(entry) => {
                    entry.running = false;
                    entry.settling = false;
                    entry.cancel = None;
                    entry.queue.clear();
                    entry.steer = None;
                    stale_watcher = entry.watcher_done.take();
                    stale = true;
                    CancellationToken::new()
                }
                None => {
                    stale = true;
                    CancellationToken::new()
                }
            }
        };
        if stale {
            // Shutdown (or eviction) raced the queue pop: drop the
            // session (kills a live child) instead of respawning, and
            // wake turn-end waiters now that running is cleared.
            if let Some(watcher) = stale_watcher {
                watcher.cancel();
            }
            drop(session);
            mirror_cancelled(&job_id, crate::kernel::jobs::JobOutcome::Killed);
            crate::kernel::jobs::notify_completion();
            notify_completion();
            break;
        }
        let outcome = session.prompt_task(&task, &cancel).await;
        let (mut status, report, usage, updates) = match outcome {
            Ok(out) => (out.status, out.report, out.usage, out.updates),
            Err(e) => ("error".to_owned(), e, zero_usage(), Vec::new()),
        };
        append_peer_events(&store, &job_id, &updates);
        // B6: freeze the round's terminal/next decision in ONE lock so a
        // concurrent watcher/steer cannot flip outcome or leak a steer.
        let mut session_slot = Some(session);
        let mut old_watcher = None;
        let frozen_gen;
        let frozen = {
            let mut reg = lock_registry();
            let generation = reg.generation;
            frozen_gen = generation;
            match reg.jobs.get_mut(&job_id) {
                Some(entry) if entry.generation == generation => {
                    let timed_out = entry.timed_out;
                    if timed_out {
                        entry.timed_out = false;
                        entry.queue.clear();
                    }
                    if timed_out || entry.queue.is_empty() {
                        // B1: keep running=true and freeze with settling;
                        // Lock 2 commits running=false + session/report.
                        entry.settling = true;
                        entry.cancel = None;
                        entry.steer = None;
                        old_watcher = entry.watcher_done.take();
                        Frozen::Term {
                            timed_out,
                            save_session: true,
                        }
                    } else {
                        let next_cancel = CancellationToken::new();
                        entry.cancel = Some(next_cancel.clone());
                        first_cancel = Some(next_cancel);
                        Frozen::Next(entry.queue.remove(0))
                    }
                }
                _ => {
                    if let Some(entry) = reg.jobs.get_mut(&job_id) {
                        entry.settling = true;
                        entry.cancel = None;
                        entry.queue.clear();
                        entry.steer = None;
                        old_watcher = entry.watcher_done.take();
                    }
                    Frozen::Term {
                        timed_out: false,
                        save_session: false,
                    }
                }
            }
        };
        if let Some(watcher) = old_watcher {
            watcher.cancel();
        }
        let is_term = matches!(frozen, Frozen::Term { .. });
        if matches!(
            frozen,
            Frozen::Term {
                timed_out: true,
                ..
            }
        ) {
            status = "timeout".to_owned();
        }
        let outcome = peer_outcome(&status);
        let mirror_status = status.clone();
        append_turn_record(&store, &job_id, &peer, &status, &report, &usage, &task);
        // Rule 8: reclaim owned live jobs before the final report enqueues.
        if is_term {
            crate::kernel::jobs::kill_owned_silent(
                &job_id,
                crate::kernel::jobs::JobOutcome::Killed,
            );
        }
        let mut reg = lock_registry();
        // B1: shutdown (generation bump) between Lock 1 and Lock 2 must
        // not hand a live PeerSession back or emit a wake report.
        let shutdown = is_term
            && (reg.generation != frozen_gen
                || reg
                    .jobs
                    .get(&job_id)
                    .is_none_or(|e| e.generation != frozen_gen));
        if shutdown {
            if let Some(entry) = reg.jobs.get_mut(&job_id) {
                entry.running = false;
                entry.settling = false;
                entry.cancel = None;
                entry.steer = None;
                entry.queue.clear();
            }
            mirror_cancelled(&job_id, crate::kernel::jobs::JobOutcome::Killed);
            drop(reg);
            drop(session_slot);
            crate::kernel::jobs::notify_completion();
            notify_completion();
            break;
        }
        let wake = !crate::kernel::jobs::owner_stopped(&parent_sid);
        push_completed(
            &mut reg,
            CompletedPeer {
                parent_sid: parent_sid.clone(),
                job_id: job_id.clone(),
                peer: peer.clone(),
                status,
                name: name.clone(),
                outcome,
                report,
                transcript_path: transcript_path_for(&job_id).to_string_lossy().into_owned(),
                usage,
                wake,
            },
        );
        match frozen {
            Frozen::Next(next_task) => {
                drop(reg);
                crate::kernel::jobs::notify_completion();
                notify_completion();
                session_opt = session_slot.take();
                task = next_task;
            }
            Frozen::Term { save_session, .. } => {
                if let Some(entry) = reg.jobs.get_mut(&job_id) {
                    entry.running = false;
                    entry.settling = false;
                    if save_session {
                        entry.session = session_slot.take();
                    }
                }
                mirror_settled(&job_id, &mirror_status);
                drop(reg);
                crate::kernel::jobs::notify_completion();
                notify_completion();
                break;
            }
        }
    }
    guard.armed = false;
}
