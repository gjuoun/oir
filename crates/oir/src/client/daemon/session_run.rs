//! Session turn loop shared by Run connections and detached control turns:
//! emits canonical protocol lines and drains queued follow-up turns.

use std::sync::Arc;

use crate::client::cli::PromptParts;
use crate::kernel::config::Config;
use crate::kernel::store::Store;

use super::host_run::{ensure_host_session, run_host_turns};
use super::proto::{ErrorKind, Line};
use super::session::RunLease;
use super::session_turn::{prepare_turn, run_one_turn};
use super::shared::Shared;

pub(super) fn runtime_error(emit: &mut dyn FnMut(Line), message: String) {
    emit(Line::Error {
        kind: ErrorKind::Runtime,
        message,
    });
}

/// Resolves host mode from the --host flag and the session agent tag.
fn host_mode(host: Option<&str>, tag: &str) -> Option<String> {
    match (host, tag.strip_prefix("host:")) {
        (Some(name), Some(t)) if name == t => Some(name.to_owned()),
        (None, Some(t)) => Some(t.to_owned()),
        _ => None,
    }
}

fn host_template(cfg: &Config, name: &str) -> Result<crate::kernel::peer::PeerTemplate, String> {
    let template = crate::kernel::peer::lookup_peer(&cfg.peer_templates, name)
        .cloned()
        .ok_or_else(|| format!("host template `{name}` not found"))?;
    if template.kind != crate::kernel::peer::PeerKind::Acp {
        return Err(format!("host template `{name}` must be type acp"));
    }
    Ok(template)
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
    host: Option<&str>,
    emit: &mut dyn FnMut(Line),
) {
    let Some(mut store) = open_store(cfg, shared, emit) else {
        return;
    };
    let sid = match ensure_host_session(&mut store, cfg, host) {
        Ok(sid) => sid,
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    let lease = match shared.sessions.begin_run(&sid) {
        Ok(lease) => lease,
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    let tag = store
        .get_session(&sid)
        .ok()
        .flatten()
        .map_or_default(|info| info.agent);
    if let Some(name) = host_mode(host, &tag) {
        let template = match host_template(cfg, &name) {
            Ok(template) => template,
            Err(msg) => {
                runtime_error(emit, msg);
                return;
            }
        };
        run_host_turns(
            cfg,
            shared,
            &sid,
            lease,
            template,
            Some(prompt.joined()),
            &mut store,
            emit,
        )
        .await;
        return;
    }
    if host.is_some() {
        runtime_error(emit, format!("session {sid} is not a host session"));
        return;
    }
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
/// A `host:<name>` session routes back into the host loop by its agent tag.
pub(crate) async fn run_detached(
    cfg: Arc<Config>,
    shared: Arc<Shared>,
    sid: String,
    lease: RunLease,
) {
    let mut emit = |_line: Line| {};
    let Some(mut store) = open_store(&cfg, &shared, &mut emit) else {
        return;
    };
    let tag = store
        .get_session(&sid)
        .ok()
        .flatten()
        .map_or_default(|info| info.agent);
    if let Some(name) = host_mode(None, &tag) {
        let template = match host_template(&cfg, &name) {
            Ok(template) => template,
            Err(msg) => {
                runtime_error(&mut emit, msg);
                return;
            }
        };
        // Queued/steered text is picked up by next_or_finish in the loop.
        run_host_turns(
            &cfg, &shared, &sid, lease, template, None, &mut store, &mut emit,
        )
        .await;
        return;
    }
    drop(store);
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
