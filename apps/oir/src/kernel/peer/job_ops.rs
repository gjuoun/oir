//! Peer job operations split from job.rs for the 300-line gate:
//! steer/kill, turn records, and shutdown cleanup.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job::{KIND_TURN, lock_registry, transcript_path_for};
use super::template::{PeerLoadError, PeerTemplate};
use crate::kernel::store::{AppendOptions, Store};

/// Most fallback steers queued behind one running peer turn.
const MAX_QUEUED_STEERS: usize = 64;

/// Everything a peer tool call needs from the calling turn.
#[derive(Clone)]
pub struct PeerCtx {
    /// Store handle shared with the daemon/turn.
    pub store: Store,
    /// Parent session the job reports back to.
    pub parent_sid: String,
    /// Session working directory (peer cwd).
    pub cwd: PathBuf,
    /// Valid peer templates (invalid names excluded).
    pub templates: Arc<Vec<PeerTemplate>>,
    /// Template parse errors, for naming failures in peer_prompt.
    pub errors: Arc<Vec<PeerLoadError>>,
    /// Max simultaneously running peer jobs (peer_max_parallel).
    pub max_parallel: u32,
}

/// Required non-blank string argument.
pub(super) fn text_arg(input: &Value, key: &str, missing: &str) -> Result<String, String> {
    match input.get(key).and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => Ok(s.to_owned()),
        _ => Err(missing.to_owned()),
    }
}

/// Optional id argument: absent/null is None, an empty string is an
/// error (a present-but-empty id is a caller mistake, not "absent").
pub(super) fn id_arg(input: &Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        Some(Value::String(_)) => Err(format!("{key} must not be empty when present")),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

/// Optional name argument: absent/blank is empty, a non-string is an
/// error. Validation ([A-Za-z0-9._-]{1,64}) is the caller's job and
/// only applies to new jobs.
pub(super) fn name_arg(input: &Value) -> Result<String, String> {
    match input.get("name") {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.trim().to_owned()),
        Some(_) => Err("name must be a string".to_owned()),
    }
}

pub(super) fn ack(job_id: &str, peer: &str, status: &str, extra: Value) -> String {
    let mut body = json!({ "job_id": job_id, "peer": peer, "status": status });
    if let (Value::Object(base), Value::Object(extra)) = (&mut body, extra) {
        base.extend(extra);
    }
    body.to_string()
}

/// Append folded peer_message/peer_tool events for one settled turn.
/// Write failures are swallowed (same let _ = precedent as
/// append_turn_record): observability must not stall turn settlement.
pub(super) fn append_peer_events(store: &Store, job_id: &str, updates: &[Value]) {
    let mut store = store.clone();
    for (kind, payload) in super::session_report::peer_event_records(updates) {
        let _ = store.append(
            job_id,
            kind,
            &payload,
            AppendOptions {
                tainted: true,
                ..AppendOptions::default()
            },
        );
    }
}

pub(super) fn append_turn_record(
    store: &Store,
    job_id: &str,
    peer: &str,
    status: &str,
    report: &str,
    usage: &Value,
    task: &str,
) {
    let mut store = store.clone();
    let payload = json!({
        "job_id": job_id,
        "peer": peer,
        "task": task,
        "status": status,
        "report": report,
        "transcript_path": transcript_path_for(job_id).to_string_lossy(),
        "usage": usage,
        "external": true,
    });
    let _ = store.append(
        job_id,
        KIND_TURN,
        &payload.to_string(),
        AppendOptions::default(),
    );
}

pub(super) fn steer(ctx: &PeerCtx, input: &Value) -> Result<String, String> {
    let job_id = id_arg(input, "job_id")?.ok_or_else(|| "peer_steer requires job_id".to_owned())?;
    let task = text_arg(input, "task", "peer_steer requires a non-empty string task")?;
    let mut reg = lock_registry();
    let generation = reg.generation;
    let entry = reg.jobs.get_mut(&job_id).ok_or_else(|| {
        format!("unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name")
    })?;
    if entry.parent_sid != ctx.parent_sid {
        return Err(format!("peer job {job_id:?} belongs to another session"));
    }
    if entry.generation != generation {
        return Err(format!(
            "peer job {job_id} was stopped by shutdown; start a new job with peer_prompt and a peer name"
        ));
    }
    if !entry.running {
        return Err(format!(
            "peer job {job_id} is not running; use peer_prompt with job_id {job_id} to continue it"
        ));
    }
    if entry.settling || entry.timed_out {
        return Err(format!(
            "peer job {job_id} is finishing; wait for its report, then continue with peer_prompt"
        ));
    }
    let peer = entry.peer.clone();
    // A turn already being cancelled cannot take a native steer (its
    // run is over and finish_run clears slot state), so queue the text
    // as the next fallback turn instead.
    let cancelling = entry
        .cancel
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled);
    let handle = if cancelling {
        None
    } else {
        entry.steer.clone()
    };
    if let Some(handle) = handle {
        // Steer outside the registry lock: the ACP mailbox is polled
        // by the turn task, so holding REGISTRY across it invites
        // lock order cycles.
        drop(reg);
        let injected = handle.steer(task.clone());
        if injected {
            return Ok(ack(&job_id, &peer, "running", json!({})));
        }
        // The lock was released across the steer call: re-check the entry
        // before queueing a fallback (the turn may have ended, or a
        // shutdown may have bumped the generation meanwhile).
        reg = lock_registry();
        let generation_now = reg.generation;
        let Some(entry) = reg.jobs.get_mut(&job_id) else {
            return Err(format!(
                "peer job {job_id} ended; start a new job with peer_prompt and a peer name"
            ));
        };
        if entry.parent_sid != ctx.parent_sid {
            return Err(format!("peer job {job_id:?} belongs to another session"));
        }
        if entry.generation != generation_now {
            return Err(format!(
                "peer job {job_id} was stopped by shutdown; start a new job with peer_prompt and a peer name"
            ));
        }
        if !entry.running {
            return Err(format!(
                "peer job {job_id} is no longer running; use peer_prompt with job_id {job_id} to continue it"
            ));
        }
        if entry.settling || entry.timed_out {
            return Err(format!(
                "peer job {job_id} is finishing; wait for its report, then continue with peer_prompt"
            ));
        }
        push_steer(entry, &job_id, task)?;
        return Ok(ack(&job_id, &peer, "running", json!({ "fallback": true })));
    }
    push_steer(entry, &job_id, task)?;
    Ok(ack(&job_id, &peer, "running", json!({ "fallback": true })))
}

/// Queue one fallback steer, bounded so a caller cannot grow the queue
/// without limit.
fn push_steer(entry: &mut super::job::JobEntry, job_id: &str, task: String) -> Result<(), String> {
    if entry.queue.len() >= MAX_QUEUED_STEERS {
        return Err(format!(
            "peer job {job_id} already has {MAX_QUEUED_STEERS} queued steers; wait for a turn to finish"
        ));
    }
    entry.queue.push(task);
    Ok(())
}

pub(super) fn kill(ctx: &PeerCtx, input: &Value) -> Result<String, String> {
    let job_id = id_arg(input, "job_id")?.ok_or_else(|| "peer_kill requires job_id".to_owned())?;
    let live = lock_registry()
        .jobs
        .get(&job_id)
        .is_some_and(|e| e.parent_sid == ctx.parent_sid && e.running);
    let res = kill_by_id(&ctx.parent_sid, &job_id)?;
    if live {
        crate::kernel::jobs::kill_owned_silent(&job_id, crate::kernel::jobs::JobOutcome::Killed);
        crate::kernel::jobs::discard_live_target(&job_id);
    }
    Ok(res)
}

/// Owner-checked peer kill by id (job_kill): under the registry lock,
/// clear the fallback steer queue and native steer handle first, then
/// cancel, so queued fallback steers never run after the kill.
pub(crate) fn kill_by_id(parent_sid: &str, job_id: &str) -> Result<String, String> {
    let mut reg = lock_registry();
    let Some(entry) = reg.jobs.get_mut(job_id) else {
        return Err(format!(
            "unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name"
        ));
    };
    if entry.parent_sid != parent_sid {
        return Err(format!("peer job {job_id:?} belongs to another session"));
    }
    let peer = entry.peer.clone();
    if entry.running {
        entry.queue.clear();
        entry.steer = None;
        if let Some(token) = &entry.cancel {
            token.cancel();
        }
        Ok(ack(job_id, &peer, "cancelled", json!({})))
    } else if entry.session.is_none() {
        Ok(ack(
            job_id,
            &peer,
            "idle",
            json!({ "detail": "this peer job has no live session; start a new job with peer_prompt and a peer name" }),
        ))
    } else {
        Ok(ack(
            job_id,
            &peer,
            "idle",
            json!({ "detail": "nothing to kill; continue with peer_prompt and job_id" }),
        ))
    }
}

/// Kill every registered peer child and cancel running turns, and bump
/// the shutdown generation so no stale job can start another turn or
/// respawn a child afterwards. Called on daemon shutdown.
pub fn kill_all_children() {
    let mut reg = lock_registry();
    reg.generation += 1;
    let mut idle_sessions = Vec::new();
    for (job_id, entry) in &mut reg.jobs {
        super::job::mirror_cancelled(job_id, crate::kernel::jobs::JobOutcome::Killed);
        if let Some(token) = entry.cancel.take() {
            token.cancel();
        }
        // Drop queued fallback steers so a cancelled turn cannot start
        // the next one (and respawn a child) during shutdown.
        entry.queue.clear();
        entry.steer = None;
        if let Some(session) = entry.session.take() {
            idle_sessions.push(session);
        }
        // Running flags stay set until the turn task settles (cancelled),
        // so slot counts never briefly under-report during shutdown.
    }
    drop(reg);
    // Dropping idle sessions kills their children outside the lock.
    drop(idle_sessions);
    super::acp_live::kill_all_live_children();
    crate::kernel::jobs::notify_completion();
    super::job_report::notify_completion();
}
