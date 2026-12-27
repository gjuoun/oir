//! Peer job operations split from job.rs for the 300-line gate:
//! steer/kill, session start, and shutdown cleanup.

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;

use serde_json::{Value, json};

use super::job::{KIND_SPAWN, KIND_TURN, lock_registry, transcript_path_for};
use super::job_session::JobSession;
use super::oir::OirPeerSession;
use super::session::PeerSession;
use super::template::{PeerKind, PeerLoadError, PeerTemplate};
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
    /// Daemon host for `type: oir` peers; None outside the daemon.
    pub oir_host: Option<Arc<dyn super::oir::OirHost>>,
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
    let peer = entry.peer.clone();
    // oir peers steer natively (injected at the next step boundary);
    // when the session is between turns the text queues behind it.
    if let Some(oir) = entry.oir.clone()
        && oir.host.steer(&oir.session_id, &task)?
    {
        return Ok(ack(&job_id, &peer, "running", json!({})));
    }
    entry.queue.push(task);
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
    static GATE: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| Mutex::new(()))
}

/// Number of currently running peer jobs (tests/diagnostics).
#[must_use]
pub fn running_count() -> usize {
    lock_registry().jobs.values().filter(|e| e.running).count()
}

/// Start the job's live session by template kind.
pub(super) async fn start_session(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
) -> Result<JobSession, String> {
    match template.kind {
        PeerKind::Acp => start_session_recorded(ctx, job_id, template)
            .await
            .map(JobSession::Acp),
        PeerKind::Oir => start_oir_session(ctx, job_id, template).map(JobSession::Oir),
    }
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

/// Create a `type: oir` peer's session record (a normal root session,
/// listed by `oir session list`) and its session handle. The job id is
/// the session id: the first turn runs on it, later turns continue it.
pub(super) fn start_oir_session(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
) -> Result<OirPeerSession, String> {
    let host = ctx.oir_host.clone().ok_or_else(|| {
        format!(
            "peer {:?} has type oir but no oir peer host is available here \
             (type oir peers only run inside the daemon)",
            template.name
        )
    })?;
    let mut store = ctx.store.clone();
    store
        .create_session(
            &ctx.cwd.to_string_lossy(),
            SessionOptions {
                id: Some(job_id.to_owned()),
                agent: format!("peer:{}", template.name),
                title: format!("peer {}", template.name),
                ..SessionOptions::default()
            },
        )
        .map_err(|e| format!("create peer session: {e}"))?;
    let payload = json!({
        "job_id": job_id,
        "peer": template.name,
        "type": template.kind.as_str(),
        "model": template.model,
        "effort": template.effort,
        "description": template.description,
    });
    let _ = store.append(
        job_id,
        KIND_SPAWN,
        &payload.to_string(),
        AppendOptions::default(),
    );
    Ok(OirPeerSession::new(
        host,
        template.clone(),
        ctx.cwd.clone(),
        job_id.to_owned(),
        transcript_path_for(job_id),
    ))
}
