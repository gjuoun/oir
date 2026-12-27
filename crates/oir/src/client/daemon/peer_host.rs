//! Daemon host for `type: oir` peers: runs another session turn in this
//! daemon (config resolved with the template's model/effort override,
//! a run lease taken on the peer session id).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::config::CliOverrides;
use crate::kernel::peer::{OirHost, OirTurnFuture, OirTurnOutcome, OirTurnRequest};

use super::proto::{Line, UsageLine};
use super::session_turn::{prepare_turn, run_one_turn};
use super::shared::Shared;

/// OirHost installed on daemon turns: peer `oir` sessions run here.
pub(crate) struct DaemonOirHost {
    shared: Arc<Shared>,
    env: Arc<BTreeMap<String, String>>,
}

impl DaemonOirHost {
    pub(crate) fn new(shared: Arc<Shared>) -> DaemonOirHost {
        let env = Arc::clone(shared.process_env());
        DaemonOirHost { shared, env }
    }

    #[cfg(test)]
    pub(crate) fn with_env(shared: Arc<Shared>, env: BTreeMap<String, String>) -> DaemonOirHost {
        DaemonOirHost {
            shared,
            env: Arc::new(env),
        }
    }
}

impl OirHost for DaemonOirHost {
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture {
        let shared = Arc::clone(&self.shared);
        let env = Arc::clone(&self.env);
        let (tx, rx) = tokio::sync::oneshot::channel();
        // The turn machinery is not Send (Rc tool state), so the peer
        // session turn runs on its own thread with a current-thread
        // runtime; only the outcome crosses back.
        let spawned = std::thread::Builder::new()
            .name("oir-peer-turn".to_owned())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(run_oir_turn(&shared, &env, request, cancel)),
                    Err(e) => Err(format!("peer turn runtime: {e}")),
                };
                let _ = tx.send(result);
            });
        Box::pin(async move {
            if spawned.is_err() {
                return Err("failed to spawn the peer turn thread".to_owned());
            }
            rx.await
                .map_err(|_| "peer turn thread ended without a result".to_owned())?
        })
    }

    fn steer(&self, session_id: &str, text: &str) -> Result<bool, String> {
        // Only a running peer session takes a steer; the check and the
        // enqueue happen under one lock so an idle session can never
        // accumulate text the turn loop would not drain.
        Ok(self
            .shared
            .sessions
            .steer_if_running(session_id, text.to_owned()))
    }
}

struct Captured {
    stop_reason: Option<String>,
    is_error: bool,
    error: Option<String>,
    result: String,
    usage: UsageLine,
}

fn usage_json(u: &UsageLine) -> Value {
    json!({
        "input_tokens": u.input_tokens,
        "output_tokens": u.output_tokens,
        "cache_read_tokens": u.cache_read_tokens,
        "cache_write_tokens": u.cache_write_tokens,
        "external": true,
    })
}

fn zero_usage() -> Value {
    json!({
        "input_tokens": 0,
        "output_tokens": 0,
        "cache_read_tokens": 0,
        "cache_write_tokens": 0,
        "external": true,
    })
}

async fn run_oir_turn(
    shared: &Arc<Shared>,
    env: &BTreeMap<String, String>,
    request: OirTurnRequest,
    cancel: CancellationToken,
) -> Result<OirTurnOutcome, String> {
    let overrides = CliOverrides {
        model: request.model.clone(),
        effort: request.effort.clone(),
        ..CliOverrides::default()
    };
    let mut cfg = (*shared
        .config(&request.cwd, &overrides, env)
        .map_err(|e| format!("peer session config: {e}"))?)
    .clone();
    // A type: oir peer session never gets peer tools: no recursive
    // peers (it would otherwise be able to spawn peers of its own).
    cfg.peer_templates = Arc::new(Vec::new());
    cfg.peer_errors = Arc::new(Vec::new());
    if let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let store = shared
        .store(&cfg)
        .map_err(|e| format!("open store: {e:?}"))?;
    let lease = shared
        .sessions
        .begin_run(&request.session_id)
        .map_err(|e| format!("peer session {}: {e}", request.session_id))?;
    if cancel.is_cancelled() {
        drop(lease);
        return Ok(OirTurnOutcome {
            session_id: request.session_id,
            status: "cancelled".to_owned(),
            stop_reason: "cancelled".to_owned(),
            report: String::new(),
            usage: zero_usage(),
            transcript: Vec::new(),
        });
    }
    let watcher = {
        let token = lease.token.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            cancel.cancelled().await;
            token.cancel();
        })
    };
    let mut captured: Option<Captured> = None;
    let mut error_line: Option<String> = None;
    let sid = request.session_id.clone();
    let start_error = {
        let mut emit = |line: Line| match line {
            Line::Result {
                stop_reason,
                is_error,
                error,
                result,
                usage,
                ..
            } => {
                captured = Some(Captured {
                    stop_reason,
                    is_error,
                    error,
                    result,
                    usage,
                });
            }
            Line::Error { message, .. } => error_line = Some(message),
            _ => {}
        };
        match prepare_turn(&cfg, shared, &sid, store, &mut emit).await {
            Some(mut ctx) => {
                // Turns queued through next_or_finish cover steers that
                // arrive after the loop's last step boundary (the tail
                // between the final step and the lease drop).
                let mut text = request.prompt.clone();
                loop {
                    run_one_turn(&mut ctx, &text, &lease.token, &mut emit).await;
                    if lease.token.is_cancelled() {
                        break;
                    }
                    match shared.sessions.next_or_finish(&sid, lease.id) {
                        Some(next) => text = next,
                        None => break,
                    }
                }
                None
            }
            None => Some(
                error_line
                    .clone()
                    .unwrap_or_else(|| "peer session could not start a turn".to_owned()),
            ),
        }
    };
    watcher.abort();
    drop(lease);
    let (status, stop_reason, report, usage) = match captured {
        Some(cap) if !cap.is_error => {
            let status = if cancel.is_cancelled() || cap.stop_reason.as_deref() == Some("cancelled")
            {
                "cancelled".to_owned()
            } else {
                match cap.stop_reason.as_deref() {
                    None | Some("" | "end_turn" | "stop") => "completed".to_owned(),
                    Some(other) => other.to_owned(),
                }
            };
            (
                status,
                cap.stop_reason.unwrap_or_default(),
                cap.result,
                usage_json(&cap.usage),
            )
        }
        Some(cap) => (
            "error".to_owned(),
            cap.stop_reason.unwrap_or_default(),
            cap.error.unwrap_or(cap.result),
            usage_json(&cap.usage),
        ),
        None => (
            "error".to_owned(),
            String::new(),
            start_error
                .or(error_line)
                .unwrap_or_else(|| "peer turn produced no result".to_owned()),
            zero_usage(),
        ),
    };
    let transcript = vec![
        json!({ "type": "prompt", "text": request.prompt }).to_string(),
        json!({
            "type": "result",
            "status": status,
            "stop_reason": stop_reason,
            "report": report,
            "usage": usage,
        })
        .to_string(),
    ];
    Ok(OirTurnOutcome {
        session_id: request.session_id,
        status,
        stop_reason,
        report,
        usage,
        transcript,
    })
}

#[cfg(test)]
#[path = "tests/peer_host.rs"]
mod tests;
