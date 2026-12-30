//! Starting a peer job's live ACP session and writing its store
//! records once the caller confirms no cancel raced the start.

use std::path::{Path, PathBuf};

use serde_json::json;

use tokio_util::sync::CancellationToken;

use super::job::{
    CompletedPeer, JobEntry, KIND_SPAWN, evict_idle, lock_registry, push_completed,
    transcript_path_for,
};
use super::job_ops::PeerCtx;
use super::session::PeerSession;
use super::template::PeerTemplate;
use crate::kernel::store::{AppendOptions, SessionOptions};

/// Start the job's live session by template kind. No store rows yet:
/// the caller checks for a cancel/abort first, then calls
/// [record_started] so a cancelled start leaves no orphan session row.
pub(super) async fn start_session(
    _ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    cwd: &Path,
    cancel: &CancellationToken,
) -> Result<PeerSession, String> {
    tokio::select! {
        res = PeerSession::start(template.clone(), cwd, transcript_path_for(job_id)) => res,
        () = cancel.cancelled() => Err(format!("peer job {job_id} was cancelled while starting")),
    }
}

/// Resolve a new job's cwd: call arg > parent cwd. Relative paths
/// join the parent cwd; the result must be an existing directory.
/// Callers resolve before reserving a job slot.
pub(super) fn resolve_job_cwd(ctx: &PeerCtx, arg: Option<&str>) -> Result<PathBuf, String> {
    let Some(raw) = arg.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(ctx.cwd.clone());
    };
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        ctx.cwd.join(raw)
    };
    match std::fs::metadata(&candidate) {
        Ok(m) if m.is_dir() => Ok(candidate),
        Ok(_) => Err(format!(
            "workdir {:?} is not a directory",
            candidate.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("workdir {:?} does not exist", candidate.display()))
        }
        Err(e) => Err(format!(
            "workdir {:?} cannot be accessed: {e}",
            candidate.display()
        )),
    }
}

/// Reserve a starting job slot (Step 4): insert the JobEntry and mirror
/// a Queued row into the kernel jobs registry so the startup window
/// is visible in job lists. Returns the registry generation.
pub(super) fn reserve_job(
    ctx: &PeerCtx,
    job_id: &str,
    peer: &str,
    name: &str,
    first_cancel: &CancellationToken,
    timeout_ms: Option<u64>,
) -> Result<u64, String> {
    let generation = {
        let mut reg = lock_registry();
        let running = reg.jobs.values().filter(|e| e.running).count();
        if running >= ctx.max_parallel.max(1) as usize {
            return Err(format!(
                "peer limit reached ({running} running, max {}); wait for a peer job to finish or kill one with peer_kill",
                ctx.max_parallel.max(1)
            ));
        }
        // B2: register inside the peer lock (peer -> jobs -> STOPPED); a
        // rejected row aborts before any JobEntry/ACP process exists.
        if !crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
            id: job_id.to_owned(),
            kind: crate::kernel::jobs::JobKind::Peer,
            state: crate::kernel::jobs::JobState::Queued,
            name: name.to_owned(),
            notify: true,
            owner_sid: ctx.parent_sid.clone(),
            timeout_ms,
        }) {
            return Err("owner session is stopped or inactive".to_owned());
        }
        let evicted = evict_idle(&mut reg);
        reg.seq += 1;
        let touched = reg.seq;
        let generation = reg.generation;
        reg.jobs.insert(
            job_id.to_owned(),
            JobEntry {
                peer: peer.to_owned(),
                name: name.to_owned(),
                parent_sid: ctx.parent_sid.clone(),
                session: None,
                steer: None,
                running: true,
                cancel: Some(first_cancel.clone()),
                queue: Vec::new(),
                touched,
                generation,
                timed_out: false,
                watcher_done: None,
                settling: false,
            },
        );
        drop(reg);
        for entry in evicted {
            if let Some(session) = &entry.session {
                session.kill_child();
            }
        }
        generation
    };
    super::job_watchdog::arm(job_id);
    Ok(generation)
}

/// Ensure a live Queued jobs row exists for a continue run: claim a
/// terminal row, or register fresh when none is live.
pub(super) fn ensure_queued_row(
    job_id: &str,
    parent_sid: &str,
    name: &str,
    timeout_ms: Option<u64>,
) -> Result<(), String> {
    if let crate::kernel::jobs::ClaimOutcome::Missing =
        crate::kernel::jobs::claim(job_id, parent_sid, crate::kernel::jobs::JobKind::Peer)
        && !crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
            id: job_id.to_owned(),
            kind: crate::kernel::jobs::JobKind::Peer,
            state: crate::kernel::jobs::JobState::Queued,
            name: name.to_owned(),
            notify: true,
            owner_sid: parent_sid.to_owned(),
            timeout_ms,
        })
    {
        return Err("owner session is stopped or inactive".to_owned());
    }
    crate::kernel::jobs::set_timeout_ms(job_id, parent_sid, timeout_ms);
    Ok(())
}

/// Write the job's store records (session row + peer_spawn event) after
/// the live session is up and the start was not cancelled.
pub(super) fn record_started(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    cwd: &Path,
    name: &str,
) -> Result<(), String> {
    let parent = ctx.parent_sid.clone();
    let payload = json!({
        "job_id": job_id,
        "peer": template.name,
        "type": template.kind.as_str(),
        "command": template.command,
        "model": template.model,
        "effort": template.effort,
        "description": template.description,
    });
    let mut store = ctx.store.clone();
    store
        .create_session(
            &cwd.to_string_lossy(),
            SessionOptions {
                id: Some(job_id.to_owned()),
                parent_session: parent,
                agent: format!("peer:{}", template.name),
                title: format!("peer {}", template.name),
                name: name.to_owned(),
                ..SessionOptions::default()
            },
        )
        .map_err(|e| format!("create peer session: {e}"))?;
    if let Ok(ev) = store.append(
        job_id,
        KIND_SPAWN,
        &payload.to_string(),
        AppendOptions {
            job_status: Some("running".to_owned()),
            job_name: name.to_owned(),
            ..AppendOptions::default()
        },
    ) {
        // Stamp the spawn event back so the jobs projection finds this
        // child session at flush time (OIR-188 Step 3).
        let _ = store.set_spawn_event(job_id, Some(ev.id));
    }
    Ok(())
}

pub(super) fn fail_start(job_id: &str, reason: &str) {
    super::job_watchdog::disarm(job_id);
    let mut reg = lock_registry();
    let timed_out = reg.jobs.get(job_id).is_some_and(|e| e.timed_out);
    if let Some(entry) = reg.jobs.remove(job_id)
        && (timed_out || !entry.queue.is_empty())
    {
        let wake = !crate::kernel::jobs::owner_stopped(&entry.parent_sid);
        push_completed(
            &mut reg,
            CompletedPeer {
                parent_sid: entry.parent_sid,
                job_id: job_id.to_owned(),
                peer: entry.peer,
                status: if timed_out {
                    "timeout".to_owned()
                } else {
                    "error".to_owned()
                },
                name: entry.name.clone(),
                outcome: if timed_out {
                    crate::kernel::jobs::JobOutcome::Timeout
                } else {
                    crate::kernel::jobs::JobOutcome::Error
                },
                report: if timed_out {
                    format!("{reason}; peer job timed out while starting")
                } else {
                    format!(
                        "{reason}; dropped queued steer(s): {}",
                        entry.queue.join(" | ")
                    )
                },
                transcript_path: transcript_path_for(job_id).to_string_lossy().into_owned(),
                usage: json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true }),
                wake,
            },
        );
    }
    // S2: mirror under the peer lock, notify after releasing it.
    if timed_out {
        super::job::mirror_settled(job_id, "timeout");
    } else {
        super::job::mirror_cancelled(job_id, crate::kernel::jobs::JobOutcome::Error);
    }
    drop(reg);
    crate::kernel::jobs::notify_completion();
    super::job_report::notify_completion();
}
