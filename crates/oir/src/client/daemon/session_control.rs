//! Control request dispatch for the daemon (list/show/steer/queue/stop).

use std::sync::Arc;

use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::llm::Usage;
use crate::kernel::stats::SessionStats;
use crate::kernel::store::{SessionInfo, Store};
use crate::kernel::types::kind;

use super::proto::{CostLine, ErrorKind, Line, Request, SessionLine, UsageLine};
use super::session::RunLease;
use super::shared::Shared;

fn runtime_error(message: String) -> Line {
    Line::Error {
        kind: ErrorKind::Runtime,
        message,
    }
}

fn open_store(cfg: &Config, shared: &Shared) -> Result<Store, String> {
    if let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create db directory {}: {e}", parent.display()))?;
    }
    shared
        .store(cfg)
        .map_err(|e| format!("failed to open db {}: {e:?}", cfg.db.display()))
}

fn session_line(cfg: &Config, store: &Store, shared: &Shared, info: &SessionInfo) -> SessionLine {
    let mut usage = Usage::default();
    let mut stop_reason: Option<String> = None;
    let mut model: Option<String> = None;
    let mut stats = SessionStats::default();
    if let Ok(events) = store.head_path(&info.id) {
        stats = SessionStats::from_events(&events);
        for ev in &events {
            if ev.kind != kind::ASSISTANT {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&ev.payload) else {
                continue;
            };
            if let Some(sr) = v.get("stop_reason").and_then(serde_json::Value::as_str) {
                stop_reason = Some(sr.to_owned());
            }
            if let Some(m) = v.get("model").and_then(serde_json::Value::as_str) {
                model = Some(m.to_owned());
            }
            if let Some(u) = v.get("usage") {
                usage.input_tokens += u
                    .get("input_tokens")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                usage.output_tokens += u
                    .get("output_tokens")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
            }
        }
    }
    if model.is_none() {
        model = cfg.model.clone();
    }
    let cost = model
        .as_deref()
        .and_then(|m| cfg.resolve_model(m).ok())
        .map(|spec| CostLine::from(&cost::compute(&usage, &spec.caps.cost)));
    SessionLine {
        id: info.id.clone(),
        title: info.title.clone(),
        cwd: info.cwd.clone(),
        created_ns: info.created_ns,
        updated_ns: info.updated_ns,
        events: info.n_events,
        state: if shared.sessions.is_running(&info.id) {
            "running".to_owned()
        } else {
            "idle".to_owned()
        },
        stop_reason,
        model,
        usage: UsageLine::from(&usage),
        cost,
        stats,
    }
}

fn spawn_detached(cfg: Arc<Config>, shared: Arc<Shared>, sid: String, lease: RunLease) {
    tokio::task::spawn_local(async move {
        super::session_run::run_detached(cfg, shared, sid, lease).await;
    });
}

/// Dispatches one control request synchronously, returning the response line.
/// An idle steer/queue starts a detached turn so the session makes progress
/// even without an open Run connection.
pub(crate) fn handle_control(request: &Request, cfg: &Arc<Config>, shared: &Arc<Shared>) -> Line {
    match request {
        Request::List => list_sessions(cfg, shared),
        Request::Show { session_id } => match open_store(cfg, shared) {
            Err(message) => runtime_error(message),
            Ok(store) => match store.get_session(session_id) {
                Ok(Some(info)) => Line::Session {
                    session: session_line(cfg, &store, shared, &info),
                },
                Ok(None) => runtime_error(format!("no session {session_id}")),
                Err(e) => runtime_error(format!("failed to read session: {e:?}")),
            },
        },
        Request::Steer { session_id, text } => control_message(cfg, shared, session_id, text, true),
        Request::Queue { session_id, text } => {
            control_message(cfg, shared, session_id, text, false)
        }
        Request::Stop { session_id } => stop_session(cfg, shared, session_id),
        Request::Run { .. } | Request::Shutdown => {
            runtime_error("invalid control request".to_owned())
        }
    }
}

fn list_sessions(cfg: &Arc<Config>, shared: &Arc<Shared>) -> Line {
    let store = match open_store(cfg, shared) {
        Ok(store) => store,
        Err(message) => return runtime_error(message),
    };
    match store.list_sessions(1000) {
        Ok(list) => Line::Sessions {
            sessions: list
                .iter()
                .map(|info| session_line(cfg, &store, shared, info))
                .collect(),
        },
        Err(e) => runtime_error(format!("failed to list sessions: {e:?}")),
    }
}

fn stop_session(cfg: &Arc<Config>, shared: &Arc<Shared>, session_id: &str) -> Line {
    let store = match open_store(cfg, shared) {
        Ok(store) => store,
        Err(message) => return runtime_error(message),
    };
    let info = match store.get_session(session_id) {
        Ok(Some(info)) => info,
        Ok(None) => return runtime_error(format!("no session {session_id}")),
        Err(e) => return runtime_error(format!("failed to read session: {e:?}")),
    };
    match shared.sessions.stop(&info.id) {
        Ok(()) => Line::Ack {
            action: "stopped".to_owned(),
            session_id: info.id,
        },
        Err(message) => runtime_error(message),
    }
}

/// Hint for a child session with no live runner (OIR-176 rule 5):
/// detached and Run turns are refused, continuation goes through the
/// owning job tool.
pub(super) fn child_session_hint(info: &SessionInfo) -> String {
    let tool = if info.agent.starts_with("peer:") {
        "peer_prompt"
    } else {
        "agent_prompt"
    };
    format!(
        "session {} is a child session; continue it with {tool} and job_id {} instead of running it directly",
        info.id, info.id
    )
}

fn control_message(
    cfg: &Arc<Config>,
    shared: &Arc<Shared>,
    session_id: &str,
    text: &str,
    steer: bool,
) -> Line {
    let store = match open_store(cfg, shared) {
        Ok(store) => store,
        Err(message) => return runtime_error(message),
    };
    let info = match store.get_session(session_id) {
        Ok(Some(info)) => info,
        Ok(None) => return runtime_error(format!("no session {session_id}")),
        Err(e) => return runtime_error(format!("failed to read session: {e:?}")),
    };
    if !info.parent_session.is_empty() && !shared.sessions.is_running(&info.id) {
        return runtime_error(child_session_hint(&info));
    }
    let running = if steer {
        shared.sessions.steer(&info.id, text.to_owned())
    } else {
        shared.sessions.queue(&info.id, text.to_owned())
    };
    if !running && let Ok(lease) = shared.sessions.begin_run(&info.id) {
        // A type: oir peer session resumed through session steer/queue
        // keeps its cleared peer surface (no recursive peers).
        let run_cfg = if info.agent.starts_with("peer:") {
            let mut c = (**cfg).clone();
            c.clear_peer_surface();
            Arc::new(c)
        } else {
            Arc::clone(cfg)
        };
        spawn_detached(run_cfg, Arc::clone(shared), info.id.clone(), lease);
    }
    Line::Ack {
        action: if steer { "steered" } else { "queued" }.to_owned(),
        session_id: info.id,
    }
}

#[cfg(test)]
#[path = "tests/session_control.rs"]
mod tests;
