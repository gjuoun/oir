//! Host-mode turn loop (OIR-160): an external ACP harness (agy) is the
//! main agent. The daemon drives its session/prompt rounds, streams
//! translated Lines, and re-injects completed peer/subagent reports as
//! the next prompt between rounds.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::kernel::config::Config;
use crate::kernel::peer::{PeerSession, PeerTemplate, transcript_path_for};
use crate::kernel::store::Store;
use crate::kernel::turn::{harness_from_command, host_system_prompt};

use super::host_report::{
    append_round, collect_reports, path_len, record_harness_session, stored_harness_session,
};
use super::host_round::host_round;
use super::proto::Line;
use super::session::RunLease;
use super::session_run::runtime_error;
use super::shared::Shared;

pub(crate) use super::host_session::ensure_host_session;

/// Runs a host session: resumes the harness session via session/load when
/// the store recorded one, otherwise spawns a fresh harness with the oir
/// HTTP MCP endpoint registered, then loops prompt rounds until the queue is empty,
/// the turn is cancelled, or a round fails.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_host_turns(
    cfg: &Config,
    shared: &Arc<Shared>,
    sid: &str,
    lease: RunLease,
    template: PeerTemplate,
    initial: Option<String>,
    store: &mut Store,
    emit: &mut dyn FnMut(Line),
) {
    let token = host_token(sid);
    shared
        .host
        .bind(token.clone(), sid.to_owned(), cfg.cwd.clone());
    let _guard = TokenGuard {
        shared,
        token: token.clone(),
    };
    let harness = harness_from_command(&template.command);
    let mcp = match mcp_entry(shared, &token) {
        Ok(entry) => vec![entry],
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    let resumed = stored_harness_session(store, sid);
    let transcript = transcript_path_for(sid);
    let started = match resumed.as_deref() {
        Some(id) => PeerSession::resume_with(template.clone(), &cfg.cwd, transcript, mcp, id).await,
        None => PeerSession::start_with(template.clone(), &cfg.cwd, transcript, mcp).await,
    };
    let mut session = match started {
        Ok(session) => Some(session),
        Err(e) => {
            runtime_error(emit, format!("host {}: {e}", template.name));
            return;
        }
    };
    if resumed.is_none()
        && let Some(s) = &session
    {
        record_harness_session(store, sid, &template.name, s.session_id());
    }
    let mut seen = path_len(store, sid);
    // The host system prompt prefixes the first prompt of a fresh
    // session only; a resumed harness session already carries it.
    let mut fresh = resumed.is_none();
    let mut next = initial;
    loop {
        let text = match next.take() {
            Some(text) => text,
            None => match shared.sessions.next_or_finish(sid, lease.id) {
                Some(text) => text,
                None => break,
            },
        };
        let prompt = if std::mem::take(&mut fresh) {
            let system = host_system_prompt(cfg, harness.as_ref());
            format!(
                "{system}

{text}"
            )
        } else {
            text
        };
        let round = host_round(session.take(), sid, &template, &prompt, &lease, emit).await;
        session = round.session;
        if let Some(outcome) = &round.outcome {
            append_round(store, sid, &template, &prompt, &round.turn, outcome);
        }
        if round.stop {
            break;
        }
        if let Some(reports) = collect_reports(store, sid, &mut seen) {
            next = Some(reports);
        } else if wait_jobs(shared, store, sid, &lease.token).await
            && let Some(reports) = collect_reports(store, sid, &mut seen)
        {
            next = Some(reports);
        }
        if lease.token.is_cancelled() {
            break;
        }
    }
    if let Some(session) = &session {
        session.kill_child_wait().await;
    }
}

/// How long the host loop waits for still-running peer/subagent jobs
/// before giving up and ending the run.
const JOB_WAIT_MAX: Duration = Duration::from_mins(30);

/// Waits while host-mode peer/subagent jobs are still running so their
/// reports can be re-injected as the next prompt. Returns true when a
/// report may be ready to collect, false when idle, cancelled, or timed
/// out.
async fn wait_jobs(shared: &Shared, store: &Store, sid: &str, cancel: &CancellationToken) -> bool {
    let started = tokio::time::Instant::now();
    let mut saw_agent = false;
    loop {
        let notified = crate::kernel::peer::completion_notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        match crate::kernel::peer::peer_wait_state(sid) {
            crate::kernel::peer::PeerWait::Ready => {
                let _ = crate::kernel::peer::inject_completed_peer(store, sid);
                return true;
            }
            crate::kernel::peer::PeerWait::Running => {}
            crate::kernel::peer::PeerWait::Idle => {
                if shared.host.agent(sid).is_some_and(|s| s.has_running()) {
                    saw_agent = true;
                } else {
                    return saw_agent;
                }
            }
        }
        if started.elapsed() >= JOB_WAIT_MAX {
            return false;
        }
        tokio::select! {
            () = &mut notified => {}
            () = tokio::time::sleep(Duration::from_millis(100)) => {}
            () = cancel.cancelled() => return false,
        }
    }
}

struct TokenGuard<'a> {
    shared: &'a Shared,
    token: String,
}

impl Drop for TokenGuard<'_> {
    fn drop(&mut self) {
        self.shared.host.remove(&self.token);
    }
}

/// The ACP `mcpServers` entry pointing the harness at the daemon's
/// loopback HTTP MCP endpoint for this host session.
fn mcp_entry(shared: &Shared, token: &str) -> Result<Value, String> {
    let addr = shared
        .http_mcp_addr()
        .ok_or_else(|| "host HTTP MCP endpoint is not listening".to_owned())?;
    Ok(json!({
        "type": "http",
        "name": crate::kernel::turn::MCP_SERVER_NAME,
        "url": format!("http://{addr}/mcp"),
        "headers": [{
            "name": "Authorization",
            "value": format!("Bearer {token}"),
        }],
    }))
}

/// A fresh unguessable host token (sha256 of session, pid, time, counter).
fn host_token(sid: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = Sha256::new();
    h.update(sid.as_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    h.update(nanos.to_le_bytes());
    let mut out = String::with_capacity(64);
    for byte in h.finalize() {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
#[path = "tests/host_run.rs"]
mod tests;
