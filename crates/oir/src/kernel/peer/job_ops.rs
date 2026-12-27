//! Peer job operations split from job.rs for the 300-line gate:
//! steer/kill, completion injection, and shutdown cleanup.

use std::path::PathBuf;
#[cfg(test)]
use std::sync::Mutex;
use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};

use super::job::{
    CompletedPeer, KIND_REPORT, KIND_SPAWN, KIND_TURN, lock_registry, transcript_path_for,
};
use super::session::PeerSession;
use super::template::{PeerLoadError, PeerTemplate};
use crate::kernel::store::{AppendOptions, SessionOptions, Store};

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

pub(super) fn str_field(input: &Value, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty())
}

pub(super) fn ack(job_id: &str, peer: &str, status: &str, extra: Value) -> String {
    let mut body = json!({ "job_id": job_id, "peer": peer, "status": status });
    if let (Value::Object(base), Value::Object(extra)) = (&mut body, extra) {
        base.extend(extra);
    }
    body.to_string()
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

pub(super) fn steer(input: &Value) -> Result<String, String> {
    let job_id =
        str_field(input, "job_id").ok_or_else(|| "peer_steer requires job_id".to_owned())?;
    let task = str_field(input, "task")
        .ok_or_else(|| "peer_steer requires a non-empty string task".to_owned())?;
    let mut reg = lock_registry();
    let entry = reg.jobs.get_mut(&job_id).ok_or_else(|| {
        format!("unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name")
    })?;
    if !entry.running {
        return Err(format!(
            "peer job {job_id} is not running; use peer_prompt with job_id {job_id} to continue it"
        ));
    }
    entry.queue.push(task);
    let peer = entry.peer.clone();
    Ok(ack(&job_id, &peer, "running", json!({ "fallback": true })))
}

pub(super) fn kill(input: &Value) -> String {
    let Some(job_id) = str_field(input, "job_id") else {
        return "peer_kill requires job_id".to_owned();
    };
    let mut reg = lock_registry();
    let Some(entry) = reg.jobs.get_mut(&job_id) else {
        return format!(
            "unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name"
        );
    };
    if entry.running {
        if let Some(token) = &entry.cancel {
            token.cancel();
        }
        let peer = entry.peer.clone();
        ack(&job_id, &peer, "cancelled", json!({}))
    } else {
        let peer = entry.peer.clone();
        ack(
            &job_id,
            &peer,
            "idle",
            json!({ "detail": "nothing to kill; continue with peer_prompt and job_id" }),
        )
    }
}

/// Take finished peer turns for one parent session (step-boundary
/// injection source).
#[must_use]
pub fn take_completed(parent_sid: &str) -> Vec<CompletedPeer> {
    let mut reg = lock_registry();
    let mut taken = Vec::new();
    let mut keep = Vec::new();
    for done in reg.completed.drain(..) {
        if done.parent_sid == parent_sid {
            taken.push(done);
        } else {
            keep.push(done);
        }
    }
    reg.completed = keep;
    taken
}

/// Append peer_report events for all completed turns of a parent
/// session. Returns true when at least one was injected. Event rows
/// carry zero tokens: peer usage lives in the payload as external.
pub fn inject_completed_peer(store: &Store, parent_sid: &str) -> bool {
    let done = take_completed(parent_sid);
    if done.is_empty() {
        return false;
    }
    let mut store = store.clone();
    for peer in done {
        let payload = json!({
            "job_id": peer.job_id,
            "peer": peer.peer,
            "status": peer.status,
            "report": peer.report,
            "transcript_path": peer.transcript_path,
            "usage": peer.usage,
            "external": true,
        });
        let _ = store.append(
            parent_sid,
            KIND_REPORT,
            &payload.to_string(),
            AppendOptions {
                tainted: true,
                ..AppendOptions::default()
            },
        );
    }
    true
}

/// Kill every registered peer child and cancel running turns.
/// Called on daemon shutdown so no harness outlives the daemon.
pub fn kill_all_children() {
    let mut reg = lock_registry();
    for entry in reg.jobs.values_mut() {
        if let Some(token) = &entry.cancel {
            token.cancel();
        }
        if let Some(child) = &entry.child
            && let Ok(mut handle) = child.lock()
        {
            let pid = handle.id();
            let _ = handle.start_kill();
            drop(handle);
            if let Some(pid) = pid {
                kill_process_group(pid);
            }
        }
        if let Some(session) = &entry.session {
            session.kill_child();
        }
    }
}

/// SIGKILL a peer child's whole process group (children spawn as
/// group leaders; see AcpConn::spawn). Best-effort.
fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// Test-only gate serializing tests that register real peer jobs
/// against the process-global registry/slot cap.
#[cfg(test)]
#[must_use]
pub fn job_test_gate() -> &'static Mutex<()> {
    static GATE: OnceLock<Mutex<()>> = OnceLock::new();
    GATE.get_or_init(|| Mutex::new(()))
}

/// Number of currently running peer jobs (tests/diagnostics).
#[must_use]
pub fn running_count() -> usize {
    lock_registry().jobs.values().filter(|e| e.running).count()
}

fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Wake every waiter of `completion_notified` after a peer turn settled.
pub(super) fn notify_completion() {
    completion_notify().notify_waiters();
}

/// Notified when any peer turn settles; call `enable` before awaiting.
pub fn completion_notified() -> tokio::sync::futures::Notified<'static> {
    completion_notify().notified()
}

/// True when any peer job of `parent_sid` is still running.
#[must_use]
pub fn has_running_for(parent_sid: &str) -> bool {
    lock_registry()
        .jobs
        .values()
        .any(|e| e.running && e.parent_sid == parent_sid)
}

/// True when a completed peer turn for `parent_sid` awaits injection.
#[must_use]
pub fn has_completed_for(parent_sid: &str) -> bool {
    lock_registry()
        .completed
        .iter()
        .any(|c| c.parent_sid == parent_sid)
}

pub(super) async fn start_session_recorded(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
) -> Result<PeerSession, String> {
    let mut store = ctx.store.clone();
    store
        .create_session(
            &ctx.cwd.to_string_lossy(),
            SessionOptions {
                id: Some(job_id.to_owned()),
                parent_session: ctx.parent_sid.clone(),
                agent: format!("peer:{}", template.name),
                title: format!("peer {}", template.name),
                ..SessionOptions::default()
            },
        )
        .map_err(|e| format!("create peer job session: {e}"))?;
    let payload = json!({
        "job_id": job_id,
        "peer": template.name,
        "type": template.kind.as_str(),
        "command": template.command,
        "model": template.model,
        "description": template.description,
    });
    let _ = store.append(
        job_id,
        KIND_SPAWN,
        &payload.to_string(),
        AppendOptions::default(),
    );
    PeerSession::start(template.clone(), &ctx.cwd, transcript_path_for(job_id)).await
}
