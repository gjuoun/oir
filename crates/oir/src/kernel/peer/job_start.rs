//! Starting a peer job's live session (ACP harness or `oir` session)
//! and writing its store records once the caller confirms no cancel
//! raced the start.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::job::{KIND_SPAWN, transcript_path_for};
use super::job_ops::PeerCtx;
use super::job_session::JobSession;
use super::oir::OirPeerSession;
use super::session::PeerSession;
use super::template::{PeerKind, PeerTemplate};
use crate::kernel::store::{AppendOptions, SessionOptions};

/// Start the job's live session by template kind. No store rows yet:
/// the caller checks for a cancel/abort first, then calls
/// [record_started] so a cancelled start leaves no orphan session row.
pub(super) async fn start_session(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    cwd: &Path,
) -> Result<JobSession, String> {
    match template.kind {
        PeerKind::Acp => PeerSession::start(template.clone(), cwd, transcript_path_for(job_id))
            .await
            .map(JobSession::Acp),
        PeerKind::Oir => start_oir_session(ctx, job_id, template, cwd).map(JobSession::Oir),
    }
}

/// Resolve a new job's cwd: call arg > template `workdir` > parent
/// cwd. Relative paths join the parent cwd; the result must be an
/// existing directory. Callers resolve before reserving a job slot.
pub(super) fn resolve_job_cwd(
    ctx: &PeerCtx,
    template: &PeerTemplate,
    arg: Option<&str>,
) -> Result<PathBuf, String> {
    let Some(raw) = arg
        .or(template.workdir.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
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

/// Create a `type: oir` peer's session handle: a normal root session,
/// listed by `oir session list`. The job id is the session id: the
/// first turn runs on it, later turns continue it.
fn start_oir_session(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    cwd: &Path,
) -> Result<OirPeerSession, String> {
    let host = ctx.oir_host.clone().ok_or_else(|| {
        format!(
            "peer {:?} has type oir but no oir peer host is available here \
             (type oir peers only run inside the daemon)",
            template.name
        )
    })?;
    Ok(OirPeerSession::new(
        host,
        template.clone(),
        cwd.to_path_buf(),
        job_id.to_owned(),
        transcript_path_for(job_id),
    ))
}

/// Write the job's store records (session row + peer_spawn event) after
/// the live session is up and the start was not cancelled.
pub(super) fn record_started(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    cwd: &Path,
) -> Result<(), String> {
    let parent = match template.kind {
        PeerKind::Acp => Some(ctx.parent_sid.clone()),
        PeerKind::Oir => None,
    };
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
                parent_session: parent.unwrap_or_default(),
                agent: format!("peer:{}", template.name),
                title: format!("peer {}", template.name),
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
