//! Control request dispatch for the daemon (list/show/steer/queue/stop).

use std::sync::Arc;

use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::llm::Usage;
use crate::kernel::stats::SessionStats;
use crate::kernel::store::{SessionInfo, Store};
use crate::kernel::types::kind;

use super::proto::{CostLine, ErrorKind, Line, PeerEventLine, Request, SessionLine, UsageLine};
use super::session::{ControlPush, RunLease};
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

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Per-field render caps for one show line (peer payloads are bounded
/// only by the 16 MiB update budget): text, thought, title, status, output.
const CLIPS: [usize; 5] = [500, 500, 200, 64, 200];

/// Derive one clipped show line from a peer_message/peer_tool event
/// payload (controls already cleaned at write time; clipped here).
fn peer_event_line(event_kind: &str, payload: &str) -> Option<PeerEventLine> {
    // Reject other event kinds (peer_turn etc.) before parsing JSON.
    if event_kind != kind::PEER_MESSAGE && event_kind != kind::PEER_TOOL {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    let field = |key: &str| v.get(key).and_then(serde_json::Value::as_str).unwrap_or("");
    let [text_max, thought_max, title_max, status_max, output_max] = CLIPS;
    let text = if event_kind == kind::PEER_MESSAGE {
        let body = clip_chars(field("text"), text_max);
        let thought = clip_chars(field("thought"), thought_max);
        if thought.is_empty() {
            body
        } else if body.is_empty() {
            format!("thought: {thought}")
        } else {
            format!("{body} thought: {thought}")
        }
    } else {
        let head = format!(
            "{} [{}]",
            clip_chars(field("title"), title_max),
            clip_chars(field("status"), status_max)
        );
        let output = clip_chars(field("output"), output_max);
        if output.is_empty() {
            head
        } else {
            format!("{head} {output}")
        }
    };
    Some(PeerEventLine {
        kind: event_kind.to_owned(),
        text,
    })
}

fn session_line(
    cfg: &Config,
    store: &Store,
    shared: &Shared,
    info: &SessionInfo,
    include_peer_events: bool,
) -> SessionLine {
    let mut usage = Usage::default();
    let mut stop_reason: Option<String> = None;
    let mut model: Option<String> = None;
    let mut stats = SessionStats::default();
    let mut peer_events: Vec<PeerEventLine> = Vec::new();
    if let Ok(events) = store.head_path(&info.id) {
        stats = SessionStats::from_events(&events);
        if include_peer_events && info.agent.starts_with("peer:") {
            peer_events = events
                .iter()
                .filter_map(|ev| peer_event_line(&ev.kind, &ev.payload))
                .collect();
        }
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
        state: if shared.sessions.is_running(&info.id)
            || crate::kernel::jobs::has_live_wake_job(&info.id)
        {
            "running".to_owned()
        } else {
            "idle".to_owned()
        },
        stop_reason,
        model,
        usage: UsageLine::from(&usage),
        cost,
        stats,
        peer_events,
    }
}

fn spawn_detached(cfg: Arc<Config>, shared: Arc<Shared>, sid: String, lease: RunLease) {
    tokio::task::spawn_local(async move {
        super::session_run::run_detached(cfg, shared, sid, lease).await;
    });
}

/// Dispatches one control request; an idle steer/queue starts a detached turn.
pub(crate) fn handle_control(request: &Request, cfg: &Arc<Config>, shared: &Arc<Shared>) -> Line {
    match request {
        Request::List => list_sessions(cfg, shared),
        Request::Show { session_id } => match open_store(cfg, shared) {
            Err(message) => runtime_error(message),
            Ok(store) => match store.get_session(session_id) {
                Ok(Some(info)) => Line::Session {
                    session: session_line(cfg, &store, shared, &info, true),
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
                .map(|info| session_line(cfg, &store, shared, info, false))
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

/// Hint for a child session with no live runner (OIR-176 rule 5): continue via the owning job tool.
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
    let is_child = !info.parent_session.is_empty();
    // S4: running check + enqueue under one Sessions lock. S3: a
    // running child session rejects queue (its executor only drains
    // steer); steer stays available. Idle child stays refused.
    match shared
        .sessions
        .enqueue_control(&info.id, text.to_owned(), steer, !is_child)
    {
        ControlPush::Running => {}
        ControlPush::RunningQueueRejected => {
            return runtime_error(format!(
                "session {} is running as a subagent job; session queue is not supported while it runs - use session steer instead",
                info.id
            ));
        }
        ControlPush::Idle => {
            if is_child {
                return runtime_error(child_session_hint(&info));
            }
            // Idle root session: queue the text, then start the
            // detached turn that consumes it. If a run raced in
            // first, the queued text is delivered as its follow-up.
            shared.sessions.queue_idle(&info.id, text.to_owned());
            if let Ok(lease) = shared.sessions.begin_run(&info.id) {
                spawn_detached(Arc::clone(cfg), Arc::clone(shared), info.id.clone(), lease);
            }
        }
    }
    Line::Ack {
        action: if steer { "steered" } else { "queued" }.to_owned(),
        session_id: info.id,
    }
}

#[cfg(test)]
#[path = "tests/session_control.rs"]
mod tests;
#[cfg(test)]
#[path = "tests/session_control_peer.rs"]
mod tests_peer;
#[cfg(test)]
#[path = "tests/session_control_runner.rs"]
mod tests_runner;
#[cfg(test)]
#[path = "tests/session_control_running.rs"]
mod tests_running;
#[cfg(test)]
#[path = "tests/session_control_watchdog.rs"]
mod tests_watchdog;
