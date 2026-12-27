//! Starting a peer job's live session (ACP harness or `oir` session)
//! and writing its store records once the session is up.

use serde_json::json;

use super::job::{KIND_SPAWN, transcript_path_for};
use super::job_ops::PeerCtx;
use super::job_session::JobSession;
use super::oir::OirPeerSession;
use super::session::PeerSession;
use super::template::{PeerKind, PeerTemplate};
use crate::kernel::store::{AppendOptions, SessionOptions};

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

/// Spawn the harness first; only a live session gets store records, so
/// a failed start leaves no orphan session row behind.
async fn start_session_recorded(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
) -> Result<PeerSession, String> {
    let session =
        PeerSession::start(template.clone(), &ctx.cwd, transcript_path_for(job_id)).await?;
    let payload = json!({
        "job_id": job_id,
        "peer": template.name,
        "type": template.kind.as_str(),
        "command": template.command,
        "model": template.model,
        "description": template.description,
    });
    record_session(
        ctx,
        job_id,
        template,
        Some(ctx.parent_sid.clone()),
        &payload,
    )?;
    Ok(session)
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
    let payload = json!({
        "job_id": job_id,
        "peer": template.name,
        "type": template.kind.as_str(),
        "model": template.model,
        "effort": template.effort,
        "description": template.description,
    });
    record_session(ctx, job_id, template, None, &payload)?;
    Ok(OirPeerSession::new(
        host,
        template.clone(),
        ctx.cwd.clone(),
        job_id.to_owned(),
        transcript_path_for(job_id),
    ))
}

fn record_session(
    ctx: &PeerCtx,
    job_id: &str,
    template: &PeerTemplate,
    parent_session: Option<String>,
    payload: &serde_json::Value,
) -> Result<(), String> {
    let mut store = ctx.store.clone();
    store
        .create_session(
            &ctx.cwd.to_string_lossy(),
            SessionOptions {
                id: Some(job_id.to_owned()),
                parent_session: parent_session.unwrap_or_default(),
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
