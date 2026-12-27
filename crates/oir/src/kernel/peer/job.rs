//! Background peer jobs: process-wide registry, prompt/steer/kill
//! entry points, per-job store records, step-boundary completion
//! injection data, and daemon-shutdown child cleanup. A job owns one
//! JobSession (ACP harness or oir session); its turn task runs detached
//! (tokio::spawn) and hands the session back to the registry when idle.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job_ops::{PeerCtx, ack, kill, steer, str_field};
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
    /// Final assistant text of the turn.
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
    pub(super) child: Option<Arc<Mutex<tokio::process::Child>>>,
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

pub(super) fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Transcript path for a job: temp_dir/oir/peer-<job>-transcript.jsonl
/// (same root as subagent report files).
#[must_use]
pub fn transcript_path_for(job_id: &str) -> PathBuf {
    std::env::temp_dir()
        .join("oir")
        .join(format!("peer-{job_id}-transcript.jsonl"))
}

pub async fn call(ctx: &PeerCtx, name: &str, input: &Value) -> Result<String, String> {
    match name {
        super::PROMPT_NAME => prompt(ctx, input).await,
        super::STEER_NAME => steer(input),
        super::KILL_NAME => Ok(kill(input)),
        other => Err(format!("unknown peer tool {other:?}")),
    }
}

async fn prompt(ctx: &PeerCtx, input: &Value) -> Result<String, String> {
    let task = str_field(input, "task")
        .ok_or_else(|| "peer_prompt requires a non-empty string task".to_owned())?;
    if let Some(job_id) = str_field(input, "job_id") {
        return continue_job(ctx, &job_id, task);
    }
    let peer = str_field(input, "peer").ok_or_else(|| {
        "peer_prompt without job_id requires peer (a peer template name)".to_owned()
    })?;
    if let Some(err) = ctx.errors.iter().find(|e| e.name == peer) {
        return Err(format!(
            "peer template {peer:?} failed to parse: {} (fix the template file or choose another peer)",
            err.message
        ));
    }
    let template = lookup_peer(&ctx.templates, &peer)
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
                child: None,
            },
        );
    }
    match super::job_ops::start_session(ctx, &job_id, &template).await {
        Ok(session) => {
            let peer = template.name.clone();
            {
                let mut reg = lock_registry();
                if let Some(entry) = reg.jobs.get_mut(&job_id) {
                    entry.child = session.child_handle();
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
