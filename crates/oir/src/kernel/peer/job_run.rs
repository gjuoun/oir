//! Peer job turn loop: runs one background peer turn at a time and
//! hands the session back to the registry when idle.

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::job::{CompletedPeer, lock_registry, transcript_path_for};
use super::job_ops::append_turn_record;
use super::job_report::notify_completion;
use super::job_session::JobSession;
use crate::kernel::store::Store;

/// Spawn the detached turn loop for one peer job.
pub(super) fn spawn_turn(
    store: Store,
    job_id: String,
    peer: String,
    parent_sid: String,
    session: JobSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    tokio::spawn(async move {
        run_turns(
            store,
            job_id,
            peer,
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
    parent_sid: String,
    session: JobSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    let mut session_opt = Some(session);
    let mut first_cancel = Some(first_cancel);
    let mut task = first_task;
    loop {
        let Some(mut session) = session_opt.take() else {
            break;
        };
        let cancel = first_cancel.take().unwrap_or_default();
        {
            let mut reg = lock_registry();
            if let Some(entry) = reg.jobs.get_mut(&job_id) {
                entry.cancel = Some(cancel.clone());
                entry.child = session.child_handle();
            }
        }
        let outcome = session.prompt_task(&task, &cancel).await;
        let (status, report, usage) = match outcome {
            Ok(out) => (out.status, out.report, out.usage),
            Err(e) => (
                "error".to_owned(),
                e,
                json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true }),
            ),
        };
        append_turn_record(&store, &job_id, &peer, &status, &report, &usage, &task);
        let mut reg = lock_registry();
        reg.completed.push(CompletedPeer {
            parent_sid: parent_sid.clone(),
            job_id: job_id.clone(),
            peer: peer.clone(),
            status,
            report,
            transcript_path: transcript_path_for(&job_id).to_string_lossy().into_owned(),
            usage,
        });
        notify_completion();
        let next = reg.jobs.get_mut(&job_id).and_then(|entry| {
            entry.cancel = None;
            if entry.queue.is_empty() {
                entry.session = Some(session);
                entry.running = false;
                None
            } else {
                session_opt = Some(session);
                Some(entry.queue.remove(0))
            }
        });
        match next {
            Some(next_task) => {
                task = next_task;
            }
            None => break,
        }
    }
}
