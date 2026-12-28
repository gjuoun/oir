//! Host-mode turn loop (OIR-160): an external ACP harness (agy) is the
//! main agent. The daemon drives its session/prompt rounds, streams
//! translated Lines, and re-injects completed peer/subagent reports as
//! the next prompt between rounds.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::client::cli::ensure_session;
use crate::kernel::config::Config;
use crate::kernel::peer::{PeerSession, PeerTemplate, transcript_path_for};
use crate::kernel::store::Store;
use crate::kernel::turn::{HarnessKind, host_system_prompt};

use super::host_kiro::prepare as prepare_kiro_mcp;
use super::host_report::{
    append_round, collect_reports, path_len, record_harness_session, stored_harness_session,
};
use super::host_round::host_round;
use super::paths::DaemonPaths;
use super::proto::Line;
use super::session::RunLease;
use super::session_run::runtime_error;
use super::shared::Shared;

/// Creates or resumes the oir session of a host run: a new host session
/// is tagged `host:<template>` so later runs route back into host mode.
pub(crate) fn ensure_host_session(
    store: &mut Store,
    cfg: &Config,
    host: Option<&str>,
) -> Result<String, String> {
    let Some(name) = host else {
        return ensure_session(store, cfg);
    };
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    let tag = format!("host:{name}");
    if let Some(id) = &cfg.session {
        if let Some(info) = store.get_session(id).map_err(|e| format!("{e:?}"))? {
            if info.agent != tag {
                return Err(format!(
                    "session {id} is not a host session for {name} (use --host {name} on a new session)"
                ));
            }
            return Ok(info.id);
        }
        return store
            .create_session(
                &cwd_s,
                crate::kernel::store::SessionOptions {
                    id: Some(id.clone()),
                    agent: tag.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("{e:?}"));
    }
    if cfg.continue_last
        && let Some(info) = store
            .latest_session_for_cwd(&cwd_s)
            .map_err(|e| format!("{e:?}"))?
    {
        if info.agent != tag {
            return Err(format!(
                "latest session {} is not a host session for {name}",
                info.id
            ));
        }
        return Ok(info.id);
    }
    store
        .create_session(
            &cwd_s,
            crate::kernel::store::SessionOptions {
                agent: tag,
                ..Default::default()
            },
        )
        .map_err(|e| format!("{e:?}"))
}

/// Runs a host session: resumes the harness session via session/load when
/// the store recorded one, otherwise spawns a fresh harness with the oir
/// MCP shim registered, then loops prompt rounds until the queue is empty,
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
    let harness = HarnessKind::from_command(&template.command);
    // kiro v3 drops ACP-passed stdio mcpServers, so it gets the shim via
    // the workspace config instead and an empty mcpServers list; the
    // guard restores that file when this run ends. Other harnesses keep
    // the ACP stdio entry.
    let mut _kiro_guard = None;
    let mcp = if harness == HarnessKind::Kiro {
        match prepare_kiro_mcp(
            shared,
            &token,
            sid,
            &cfg.cwd,
            &template.name,
            &template.command,
        ) {
            Ok(guard) => {
                _kiro_guard = Some(guard);
                Vec::new()
            }
            Err(msg) => {
                runtime_error(emit, msg);
                return;
            }
        }
    } else {
        match mcp_entry(shared, &token, sid) {
            Ok(entry) => vec![entry],
            Err(msg) => {
                runtime_error(emit, msg);
                return;
            }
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
            let system = host_system_prompt(cfg, harness);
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
        session.kill_child();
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

/// The ACP `mcpServers` entry that spawns `oir mcp-serve` for this host
/// session.
fn mcp_entry(shared: &Shared, token: &str, sid: &str) -> Result<Value, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate the oir executable for mcp-serve: {e}"))?;
    let socket = DaemonPaths::from_env(shared.process_env()).socket;
    Ok(json!({
        "name": crate::kernel::turn::MCP_SERVER_NAME,
        "command": exe.to_string_lossy(),
        "args": ["mcp-serve"],
        "env": {
            "OIR_DAEMON_SOCKET": socket.to_string_lossy(),
            "OIR_HOST_TOKEN": token,
            "OIR_HOST_SESSION": sid,
        }
    }))
}

/// A fresh unguessable shim token (sha256 of session, pid, time, counter).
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
