//! Host-mode turn loop (OIR-160): an external ACP harness (agy) is the
//! main agent. The daemon drives its session/prompt rounds, streams
//! translated Lines, and re-injects completed peer/subagent reports as
//! the next prompt between rounds.

use std::sync::Arc;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::client::cli::ensure_session;
use crate::kernel::config::Config;
use crate::kernel::peer::{PeerSession, PeerTemplate, transcript_path_for};
use crate::kernel::store::Store;
use crate::kernel::turn::{HarnessKind, host_system_prompt};

use super::host_report::{collect_reports, path_len};
use super::host_update::HostTurn;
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

/// Runs a host session: spawns the harness with the oir MCP shim
/// registered, then loops prompt rounds until the queue is empty, the
/// turn is cancelled, or a round fails.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_host_turns(
    cfg: &Config,
    shared: &Arc<Shared>,
    sid: &str,
    lease: RunLease,
    template: PeerTemplate,
    initial: Option<String>,
    store: Store,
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
    let mcp = match mcp_entry(shared, &token, sid) {
        Ok(entry) => vec![entry],
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    let mut session =
        match PeerSession::start_with(template.clone(), &cfg.cwd, transcript_path_for(sid), mcp)
            .await
        {
            Ok(session) => Some(session),
            Err(e) => {
                runtime_error(emit, format!("host {}: {e}", template.name));
                return;
            }
        };
    let mut seen = path_len(&store, sid);
    // Host system prompt prefixes the first prompt of a fresh session;
    // a resumed host session already carries it.
    let prefixed = |text: String| {
        let harness = HarnessKind::from_command(&template.command);
        let prompt = host_system_prompt(cfg, shared.process_env(), sid, harness);
        format!("{prompt}\n\n{text}")
    };
    let mut next = initial.map(|t| if seen == 0 { prefixed(t) } else { t });
    loop {
        let text = match next.take() {
            Some(text) => text,
            None => match shared.sessions.next_or_finish(sid, lease.id) {
                Some(text) => text,
                None => break,
            },
        };
        let round = host_round(session.take(), sid, &template, &text, &lease, emit).await;
        session = round.session;
        if round.stop {
            break;
        }
        if let Some(reports) = collect_reports(&store, sid, &mut seen) {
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

struct TokenGuard<'a> {
    shared: &'a Shared,
    token: String,
}

impl Drop for TokenGuard<'_> {
    fn drop(&mut self) {
        self.shared.host.remove(&self.token);
    }
}

struct RoundEnd {
    session: Option<PeerSession>,
    stop: bool,
}

/// One host round: streams the harness updates as Lines, then emits the
/// final Result line. `stop` ends the loop on cancel or error.
async fn host_round(
    session: Option<PeerSession>,
    sid: &str,
    template: &PeerTemplate,
    text: &str,
    lease: &RunLease,
    emit: &mut dyn FnMut(Line),
) -> RoundEnd {
    let Some(mut owned) = session else {
        return RoundEnd {
            session: None,
            stop: true,
        };
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    let cancel = lease.token.clone();
    let sid_s = sid.to_owned();
    let text_s = text.to_owned();
    let handle = tokio::spawn(async move {
        let mut turn = HostTurn::default();
        let sender = tx;
        let res = {
            let mut on_update = |update: &Value| {
                for line in turn.update(&sid_s, update) {
                    let _ = sender.send(line);
                }
            };
            owned
                .prompt_task_stream(&text_s, &cancel, &mut on_update)
                .await
        };
        (owned, turn, res)
    });
    while let Some(line) = rx.recv().await {
        emit(line);
    }
    let Ok((session_back, mut turn, res)) = handle.await else {
        runtime_error(emit, format!("host {}: turn task failed", template.name));
        return RoundEnd {
            session: None,
            stop: true,
        };
    };
    let outcome = match res {
        Ok(outcome) => outcome,
        Err(e) => {
            runtime_error(emit, format!("host {}: {e}", template.name));
            return RoundEnd {
                session: Some(session_back),
                stop: true,
            };
        }
    };
    let model = template
        .model
        .clone()
        .unwrap_or_else(|| template.name.clone());
    let raw = outcome
        .usage
        .get("raw")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let response = json!({ "stopReason": outcome.stop_reason, "usage": raw });
    let mut line = turn.result_line(sid, &template.name, &model, &response);
    if let Line::Result {
        result,
        is_error,
        stop_reason,
        ..
    } = &mut line
    {
        if !outcome.report.is_empty() {
            *result = outcome.report.clone();
        }
        *is_error = outcome.status == "error";
        if outcome.status == "cancelled" {
            *stop_reason = Some("cancelled".to_owned());
        }
    }
    emit(line);
    let stop =
        outcome.status == "cancelled" || outcome.status == "error" || lease.token.is_cancelled();
    RoundEnd {
        session: Some(session_back),
        stop,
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
