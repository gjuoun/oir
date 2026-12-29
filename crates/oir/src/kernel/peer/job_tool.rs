//! Peer tool entry points split from job.rs for the 300-line gate:
//! prompt / continue / start, the start-phase drop guard, and the
//! failed-start cleanup.

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job::{
    CompletedPeer, JobEntry, evict_idle, lock_registry, push_completed, transcript_path_for,
};
use super::job_ops::{PeerCtx, ack, id_arg, kill, steer, text_arg};
use super::lookup_peer;
use super::template::PeerTemplate;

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
    let workdir = id_arg(input, "workdir")?;
    match (job_id, peer) {
        (Some(_), Some(_)) => Err(
            "peer_prompt takes either job_id (continue a job) or peer (start a new job), not both"
                .to_owned(),
        ),
        (Some(job_id), None) => continue_job(ctx, &job_id, task),
        (None, Some(peer)) => start_named(ctx, &peer, task, workdir).await,
        (None, None) => {
            Err("peer_prompt without job_id requires peer (a peer template name)".to_owned())
        }
    }
}

async fn start_named(
    ctx: &PeerCtx,
    peer: &str,
    task: String,
    workdir: Option<String>,
) -> Result<String, String> {
    if let Some(err) = ctx.errors.iter().find(|e| e.name == peer) {
        return Err(format!(
            "peer template {peer:?} is not usable: {} (fix the template file or choose another peer)",
            err.message
        ));
    }
    let template = lookup_peer(&ctx.templates, peer)
        .ok_or_else(|| {
            let known: Vec<&str> = ctx.templates.iter().map(|t| t.name.as_str()).collect();
            format!("unknown peer {peer:?} (available: {})", known.join(", "))
        })?
        .clone();
    start_job(ctx, template, task, workdir).await
}

fn continue_job(ctx: &PeerCtx, job_id: &str, task: String) -> Result<String, String> {
    let cancel = CancellationToken::new();
    let (session, peer, parent_sid) = {
        let mut reg = lock_registry();
        let generation = reg.generation;
        reg.seq += 1;
        let seq = reg.seq;
        let running = reg.jobs.values().filter(|e| e.running).count();
        let entry = reg.jobs.get_mut(job_id).ok_or_else(|| {
            format!("unknown peer job {job_id:?}; start a new job with peer_prompt and a peer name")
        })?;
        if entry.parent_sid != ctx.parent_sid {
            return Err(format!("peer job {job_id:?} belongs to another session"));
        }
        if entry.generation != generation {
            // Keep a still-running stale entry until its turn settles so
            // slot counts and turn-end waits do not under-report.
            if !entry.running {
                reg.jobs.remove(job_id);
            }
            return Err(format!(
                "peer job {job_id} was stopped by shutdown; start a new job with peer_prompt and a peer name"
            ));
        }
        if entry.running {
            return Err(format!(
                "peer job {job_id} is running; use peer_steer with job_id {job_id} to steer it (peer_prompt continues a finished job)"
            ));
        }
        if running >= ctx.max_parallel.max(1) as usize {
            return Err(format!(
                "peer limit reached ({running} running, max {}); wait for a peer job to finish or kill one with peer_kill",
                ctx.max_parallel.max(1)
            ));
        }
        let session = entry
            .session
            .take()
            .ok_or_else(|| format!("peer job {job_id} has no live session; start a new job"))?;
        // Defensive: an idle job should never carry queued steers, but
        // drop any leftovers so they cannot run after the new task.
        entry.queue.clear();
        entry.running = true;
        entry.cancel = Some(cancel.clone());
        entry.steer = Some(session.steer_handle());
        entry.touched = seq;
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

/// Drop guard for the start phase: until the turn task takes over, a
/// panic/abort here must remove the reserved slot and wake waiters.
struct StartGuard {
    job_id: String,
    armed: bool,
}

impl StartGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        if self.armed {
            fail_start(&self.job_id, "peer job was aborted while starting");
        }
    }
}

/// Remove a failed/cancelled starting job and surface any steer queued
/// while it was starting as an error report instead of dropping it.
fn fail_start(job_id: &str, reason: &str) {
    let mut reg = lock_registry();
    if let Some(entry) = reg.jobs.remove(job_id)
        && !entry.queue.is_empty()
    {
        push_completed(
            &mut reg,
            CompletedPeer {
                parent_sid: entry.parent_sid,
                job_id: job_id.to_owned(),
                peer: entry.peer,
                status: "error".to_owned(),
                report: format!(
                    "{reason}; dropped queued steer(s): {}",
                    entry.queue.join(" | ")
                ),
                transcript_path: transcript_path_for(job_id).to_string_lossy().into_owned(),
                usage: json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true }),
            },
        );
    }
    drop(reg);
    super::job_report::notify_completion();
}

async fn start_job(
    ctx: &PeerCtx,
    template: PeerTemplate,
    task: String,
    workdir: Option<String>,
) -> Result<String, String> {
    // Resolve/validate cwd before minting an id or reserving a slot.
    let cwd = super::job_start::resolve_job_cwd(ctx, &template, workdir.as_deref())?;
    let job_id = {
        let store = ctx.store.clone();
        store
            .new_session_id()
            .map_err(|e| format!("mint peer job id: {e}"))?
    };
    // Reserve the slot before spawning so parallel prompts cannot
    // overshoot peer_max_parallel while the session starts.
    let first_cancel = CancellationToken::new();
    let generation = {
        let mut reg = lock_registry();
        let running = reg.jobs.values().filter(|e| e.running).count();
        if running >= ctx.max_parallel.max(1) as usize {
            return Err(format!(
                "peer limit reached ({running} running, max {}); wait for a peer job to finish or kill one with peer_kill",
                ctx.max_parallel.max(1)
            ));
        }
        let evicted = evict_idle(&mut reg);
        reg.seq += 1;
        let touched = reg.seq;
        let generation = reg.generation;
        reg.jobs.insert(
            job_id.clone(),
            JobEntry {
                peer: template.name.clone(),
                parent_sid: ctx.parent_sid.clone(),
                session: None,
                steer: None,
                running: true,
                cancel: Some(first_cancel.clone()),
                queue: Vec::new(),
                touched,
                generation,
            },
        );
        // Drop evicted idle entries (their children) outside the lock.
        drop(reg);
        for entry in evicted {
            if let Some(session) = &entry.session {
                session.kill_child();
            }
        }
        generation
    };
    let mut guard = StartGuard {
        job_id: job_id.clone(),
        armed: true,
    };
    match super::job_start::start_session(ctx, &job_id, &template, &cwd).await {
        Ok(session) => {
            let cancelled = first_cancel.is_cancelled() || {
                let reg = lock_registry();
                reg.generation != generation
                    || reg
                        .jobs
                        .get(&job_id)
                        .is_none_or(|e| e.generation != generation)
            };
            if cancelled {
                // peer_kill / shutdown landed while the session was
                // starting: drop it (its Drop kills a child) and stop.
                session.kill_child();
                guard.disarm();
                let reason = format!("peer job {job_id} was cancelled while starting");
                fail_start(&job_id, &reason);
                return Err(reason);
            }
            if let Err(e) = super::job_start::record_started(ctx, &job_id, &template, &cwd) {
                session.kill_child();
                guard.disarm();
                fail_start(&job_id, &e);
                return Err(e);
            }
            let peer = template.name.clone();
            // Re-check after the store write: a shutdown or kill that
            // landed meanwhile must not report "running" or leave the
            // recorded session row behind as a live job.
            let still_valid = {
                let mut reg = lock_registry();
                let generation_now = reg.generation;
                // Check the cancel token inside the lock so a peer_kill
                // landing just before it is always observed.
                !first_cancel.is_cancelled()
                    && match reg.jobs.get_mut(&job_id) {
                        Some(entry) if entry.generation == generation_now => {
                            entry.steer = Some(session.steer_handle());
                            true
                        }
                        _ => false,
                    }
            };
            if !still_valid {
                session.kill_child();
                guard.disarm();
                let reason = format!("peer job {job_id} was cancelled while starting");
                fail_start(&job_id, &reason);
                return Err(reason);
            }
            guard.disarm();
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
            guard.disarm();
            fail_start(&job_id, &e);
            Err(e)
        }
    }
}
