//! Background peer jobs: process-wide registry, prompt/steer/kill
//! entry points, per-job store records, step-boundary completion
//! injection data, and daemon-shutdown child cleanup. A job owns one
//! JobSession (ACP harness or oir session); its turn task runs detached
//! (tokio::spawn) and hands the session back to the registry when idle.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job_ops::{PeerCtx, ack, id_arg, kill, steer, text_arg};
use super::job_session::{JobSession, OirHandle};
use super::template::{PeerTemplate, lookup_peer};

/// Event kind recorded on the job session when it starts.
pub const KIND_SPAWN: &str = "peer_spawn";
/// Event kind recorded on the job session after each finished turn.
pub const KIND_TURN: &str = "peer_turn";
/// Event kind injected into the parent session at a step boundary.
pub const KIND_REPORT: &str = "peer_report";

/// One finished peer turn awaiting step-boundary injection.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletedPeer {
    /// Parent session to inject into.
    pub parent_sid: String,
    /// Peer job id.
    pub job_id: String,
    /// Peer template name.
    pub peer: String,
    /// completed | cancelled | error | stopReason passthrough.
    pub status: String,
    /// Assistant text summary of the turn.
    pub report: String,
    /// Transcript JSONL path.
    pub transcript_path: String,
    /// Normalized usage (external ledger shape).
    pub usage: Value,
}

pub(super) struct JobEntry {
    pub(super) peer: String,
    pub(super) parent_sid: String,
    pub(super) session: Option<JobSession>,
    /// Host + oir session id for steering a `type: oir` job.
    pub(super) oir: Option<OirHandle>,
    pub(super) running: bool,
    pub(super) cancel: Option<CancellationToken>,
    pub(super) queue: Vec<String>,
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) jobs: HashMap<String, JobEntry>,
    pub(super) completed: Vec<CompletedPeer>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

/// Push a completed turn, keeping the pending queue bounded (oldest
/// dropped first when a parent never drains its reports).
pub(super) fn push_completed(reg: &mut Registry, done: CompletedPeer) {
    if reg.completed.len() >= 256 {
        reg.completed.remove(0);
    }
    reg.completed.push(done);
}

pub(super) fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Transcript path for a job: temp_dir/oir/peer-<job>-transcript.jsonl
/// (same root as subagent report files). The job id is reduced to safe
/// path characters before use.
#[must_use]
pub fn transcript_path_for(job_id: &str) -> PathBuf {
    let safe: String = job_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    std::env::temp_dir()
        .join("oir")
        .join(format!("peer-{safe}-transcript.jsonl"))
}

/// Open a private append-only transcript file (file 0600, dir 0700
/// on Unix). None when the path cannot be created.
pub(super) fn open_private_append(path: &std::path::Path) -> Option<std::fs::File> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    opts.open(path).ok()
}

pub async fn call(ctx: &PeerCtx, name: &str, input: &Value) -> Result<String, String> {
    match name {
        super::PROMPT_NAME => prompt(ctx, input).await,
        super::STEER_NAME => steer(ctx, input),
        super::KILL_NAME => kill(ctx, input),
        other => Err(format!("unknown peer tool {other:?}")),
    }
}

async fn prompt(ctx: &PeerCtx, input: &Value) -> Result<String, String> {
    let task = text_arg(
        input,
        "task",
        "peer_prompt requires a non-empty string task",
    )?;
    let job_id = id_arg(input, "job_id")?;
    let peer = id_arg(input, "peer")?;
    match (job_id, peer) {
        (Some(_), Some(_)) => Err(
            "peer_prompt takes either job_id (continue a job) or peer (start a new job), not both"
                .to_owned(),
        ),
        (Some(job_id), None) => continue_job(ctx, &job_id, task),
        (None, Some(peer)) => start_named(ctx, &peer, task).await,
        (None, None) => {
            Err("peer_prompt without job_id requires peer (a peer template name)".to_owned())
        }
    }
}

async fn start_named(ctx: &PeerCtx, peer: &str, task: String) -> Result<String, String> {
    if let Some(err) = ctx.errors.iter().find(|e| e.name == peer) {
        return Err(format!(
            "peer template {peer:?} failed to parse: {} (fix the template file or choose another peer)",
            err.message
        ));
    }
    let template = lookup_peer(&ctx.templates, peer)
        .ok_or_else(|| {
            let known: Vec<&str> = ctx.templates.iter().map(|t| t.name.as_str()).collect();
            format!("unknown peer {peer:?} (available: {})", known.join(", "))
        })?
        .clone();
    start_job(ctx, template, task).await
}

fn continue_job(ctx: &PeerCtx, job_id: &str, task: String) -> Result<String, String> {
    let cancel = CancellationToken::new();
    let (session, peer, parent_sid) = {
        let mut reg = lock_registry();
        let entry = reg.jobs.get_mut(job_id).ok_or_else(|| {
            format!("unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name")
        })?;
        if entry.parent_sid != ctx.parent_sid {
            return Err(format!("peer job {job_id:?} belongs to another session"));
        }
        if entry.running {
            return Err(format!(
                "peer job {job_id} is running; use peer_steer with job_id {job_id} to steer it (peer_prompt continues a finished job)"
            ));
        }
        let session = entry
            .session
            .take()
            .ok_or_else(|| format!("peer job {job_id} has no live session; start a new job"))?;
        entry.running = true;
        entry.cancel = Some(cancel.clone());
        (session, entry.peer.clone(), entry.parent_sid.clone())
    };
    super::job_run::spawn_turn(
        ctx.store.clone(),
        job_id.to_owned(),
        peer.clone(),
        parent_sid,
        session,
        task,
        cancel,
    );
    Ok(ack(job_id, &peer, "running", json!({})))
}

async fn start_job(ctx: &PeerCtx, template: PeerTemplate, task: String) -> Result<String, String> {
    let job_id = {
        let store = ctx.store.clone();
        store
            .new_session_id()
            .map_err(|e| format!("mint peer job id: {e}"))?
    };
    // Reserve the slot before spawning so parallel prompts cannot
    // overshoot peer_max_parallel while the session starts.
    let first_cancel = CancellationToken::new();
    {
        let mut reg = lock_registry();
        let running = reg.jobs.values().filter(|e| e.running).count();
        if running >= ctx.max_parallel.max(1) as usize {
            return Err(format!(
                "peer limit reached ({running} running, max {}); wait for a peer job to finish or kill one with peer_kill",
                ctx.max_parallel.max(1)
            ));
        }
        if reg.jobs.len() >= 512 {
            // Bound the registry: drop idle job entries at the cap.
            reg.jobs.retain(|_, e| e.running);
        }
        reg.jobs.insert(
            job_id.clone(),
            JobEntry {
                peer: template.name.clone(),
                parent_sid: ctx.parent_sid.clone(),
                session: None,
                oir: None,
                running: true,
                cancel: Some(first_cancel.clone()),
                queue: Vec::new(),
            },
        );
    }
    match super::job_ops::start_session(ctx, &job_id, &template).await {
        Ok(session) => {
            if first_cancel.is_cancelled() {
                // peer_kill / shutdown landed while the session was
                // starting: drop it (its Drop kills a child) and stop.
                session.kill_child();
                lock_registry().jobs.remove(&job_id);
                return Err(format!("peer job {job_id} was cancelled while starting"));
            }
            let peer = template.name.clone();
            {
                let mut reg = lock_registry();
                if let Some(entry) = reg.jobs.get_mut(&job_id) {
                    entry.oir = session.oir_handle();
                }
            }
            super::job_run::spawn_turn(
                ctx.store.clone(),
                job_id.clone(),
                peer.clone(),
                ctx.parent_sid.clone(),
                session,
                task,
                first_cancel.clone(),
            );
            Ok(ack(&job_id, &peer, "running", json!({})))
        }
        Err(e) => {
            lock_registry().jobs.remove(&job_id);
            Err(e)
        }
    }
}
