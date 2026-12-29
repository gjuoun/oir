//! Starting a peer job's live ACP session and writing its store
//! records once the caller confirms no cancel raced the start.

use std::path::{Path, PathBuf};

use serde_json::json;

use tokio_util::sync::CancellationToken;

use super::job::{JobEntry, KIND_SPAWN, evict_idle, lock_registry, transcript_path_for};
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
) -> Result<PeerSession, String> {
    PeerSession::start(template.clone(), cwd, transcript_path_for(job_id)).await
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
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Peer,
        state: crate::kernel::jobs::JobState::Queued,
        name: name.to_owned(),
        notify: true,
        owner_sid: ctx.parent_sid.clone(),
        timeout_ms: None,
    });
    Ok(generation)
}

/// Ensure a live Queued jobs row exists for a continue run: claim a
/// terminal row, or register fresh when none is live.
pub(super) fn ensure_queued_row(job_id: &str, parent_sid: &str, name: &str) {
    if let crate::kernel::jobs::ClaimOutcome::Missing =
        crate::kernel::jobs::claim(job_id, parent_sid, crate::kernel::jobs::JobKind::Peer)
    {
        crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
            id: job_id.to_owned(),
            kind: crate::kernel::jobs::JobKind::Peer,
            state: crate::kernel::jobs::JobState::Queued,
            name: name.to_owned(),
            notify: true,
            owner_sid: parent_sid.to_owned(),
            timeout_ms: None,
        });
    }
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
    let _ = store.append(
        job_id,
        KIND_SPAWN,
        &payload.to_string(),
        AppendOptions::default(),
    );
    Ok(())
}
