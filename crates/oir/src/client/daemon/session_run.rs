//! Session turn loop shared by Run connections and detached control turns:
//! emits canonical protocol lines and drains queued follow-up turns.

use std::sync::Arc;

use crate::client::cli::PromptParts;
use crate::client::cli::ensure_session;
use crate::kernel::config::Config;
use crate::kernel::store::Store;

use super::proto::{ErrorKind, Line};
use super::session::RunLease;
use super::session_control::child_session_hint;
use super::session_turn::{prepare_turn, run_one_turn};
use super::shared::Shared;

pub(super) fn runtime_error(emit: &mut dyn FnMut(Line), message: String) {
    emit(Line::Error {
        kind: ErrorKind::Runtime,
        message,
    });
}

fn open_store(cfg: &Config, shared: &Shared, emit: &mut dyn FnMut(Line)) -> Option<Store> {
    if let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        runtime_error(
            emit,
            format!("failed to create db directory {}: {e}", parent.display()),
        );
        return None;
    }
    match shared.store(cfg) {
        Ok(store) => Some(store),
        Err(e) => {
            runtime_error(
                emit,
                format!("failed to open db {}: {e:?}", cfg.db.display()),
            );
            None
        }
    }
}

/// Runs a client Run request: creates/resumes the session, streams its turns,
/// then keeps starting queued follow-up turns on the same connection until the
/// queue is empty.
pub(crate) async fn run_session(
    cfg: &Config,
    shared: &Arc<Shared>,
    prompt: &PromptParts,
    emit: &mut dyn FnMut(Line),
) {
    let Some(mut store) = open_store(cfg, shared, emit) else {
        return;
    };
    let sid = match ensure_session(&mut store, cfg) {
        Ok(sid) => sid,
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    if let Ok(Some(info)) = store.get_session(&sid)
        && !info.parent_session.is_empty()
    {
        runtime_error(emit, child_session_hint(&info));
        return;
    }
    let lease = match shared.sessions.begin_run(&sid) {
        Ok(lease) => lease,
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    // A resumed type: oir peer session keeps its cleared peer surface.
    let owned = store
        .get_session(&sid)
        .ok()
        .flatten()
        .filter(|info| info.agent.starts_with("peer:"))
        .map(|_| {
            let mut c = cfg.clone();
            c.clear_peer_surface();
            c
        });
    let cfg = owned.as_ref().unwrap_or(cfg);
    run_turns(cfg, shared, &sid, lease, Some(prompt.joined()), emit).await;
}

/// Runs a detached turn loop started by an idle steer/queue control request.
pub(crate) async fn run_detached(
    cfg: Arc<Config>,
    shared: Arc<Shared>,
    sid: String,
    lease: RunLease,
) {
    let mut emit = |_line: Line| {};
    run_turns(&cfg, &shared, &sid, lease, None, &mut emit).await;
}

async fn run_turns(
    cfg: &Config,
    shared: &Arc<Shared>,
    sid: &str,
    lease: RunLease,
    initial: Option<String>,
    emit: &mut dyn FnMut(Line),
) {
    let Some(store) = open_store(cfg, shared, emit) else {
        return;
    };
    let Some(mut ctx) = prepare_turn(cfg, shared, sid, store, emit).await else {
        return;
    };
    let mut next = initial;
    loop {
        let text = match next.take() {
            Some(text) => text,
            None => match shared.sessions.next_or_finish(sid, lease.id) {
                Some(text) => text,
                None => break,
            },
        };
        if run_one_turn(&mut ctx, &text, &lease.token, emit).await {
            break;
        }
        if lease.token.is_cancelled() {
            break;
        }
    }
}
