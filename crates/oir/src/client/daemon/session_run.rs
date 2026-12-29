//! Session runner loop shared by Run connections and detached control
//! turns (OIR-179): one prepared context, four sampling branches
//! (initial/queued text, pop_next text, pending-wake turn, live-job
//! wait) until quiescent or cancelled.

use std::sync::Arc;

use crate::client::cli::PromptParts;
use crate::client::cli::{ensure_session, select_turn_model};
use crate::kernel::config::{CacheRetention, Config};
use crate::kernel::store::Store;

use super::proto::{ErrorKind, Line};
use super::session::{RunLease, Sessions};
use super::session_control::child_session_hint;
use super::session_finish::NextStep;
use super::session_turn::{OneTurn, prepare_turn, run_one_turn};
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
    sid_slot: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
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
        Ok(lease) => {
            if let Ok(mut slot) = sid_slot.lock() {
                *slot = Some(sid.clone());
            }
            lease
        }
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    // S3: record model/effort on the row only for a run that was
    // neither rejected as a child session nor turned away as busy.
    let (cfg_model, _) = select_turn_model(cfg);
    let _ = store.set_run_config(&sid, cfg_model.as_deref().unwrap_or_default(), &cfg.effort);
    run_turns(cfg, shared, &sid, lease, Some(prompt.joined()), false, emit).await;
}

/// Runs a detached turn loop started by an idle steer/queue control request.
pub(crate) async fn run_detached(
    cfg: Arc<Config>,
    shared: Arc<Shared>,
    sid: String,
    lease: RunLease,
) {
    let mut emit = |_line: Line| {};
    run_turns(&cfg, &shared, &sid, lease, None, true, &mut emit).await;
}

async fn run_turns(
    cfg: &Config,
    shared: &Arc<Shared>,
    sid: &str,
    lease: RunLease,
    initial: Option<String>,
    from_row: bool,
    emit: &mut dyn FnMut(Line),
) {
    // OIR-183 follow-up: remember this run's retention for a later
    // watchdog wake (covers run_session and run_detached entry paths).
    shared
        .sessions
        .record_last_retention(sid, cfg.cache_retention);
    let Some(store) = open_store(cfg, shared, emit) else {
        return;
    };
    let Some(mut ctx) = prepare_turn(cfg, shared, sid, store, from_row, emit).await else {
        return;
    };
    let mut next = initial;
    // Runner loop (OIR-179 Step 6): initial/queue text, then
    // pop_next steer/queue text, then a prompt=None wake turn when
    // a result is pending, else wait on live jobs; quiescent exits
    // via the atomic next_or_finish. prepare_turn ran once above.
    loop {
        if lease.token.is_cancelled() {
            break;
        }
        if let Some(text) = next.take() {
            if matches!(
                run_one_turn(&mut ctx, Some(&text), &lease.token, emit).await,
                OneTurn::Cancelled
            ) {
                break;
            }
            continue;
        }
        if let Some(text) = shared.sessions.pop_next(sid, lease.id) {
            if matches!(
                run_one_turn(&mut ctx, Some(&text), &lease.token, emit).await,
                OneTurn::Cancelled
            ) {
                break;
            }
            continue;
        }
        if lease.token.is_cancelled() {
            break;
        }
        match crate::kernel::jobs::wake_state(sid) {
            crate::kernel::jobs::WakeCheck::PendingWake => {
                // B6/N2: only a store error re-queues the pending
                // wake (break instead of tight-looping on it). An
                // LLM/flush error already injected and acked the
                // wake, so keep looping to drain acked queue/steer
                // and any job that settled during the failed turn.
                match run_one_turn(&mut ctx, None, &lease.token, emit).await {
                    OneTurn::Done | OneTurn::LlmError => {}
                    OneTurn::Cancelled | OneTurn::StoreError => break,
                }
            }
            crate::kernel::jobs::WakeCheck::LiveJobs => {
                let jobs_n = crate::kernel::jobs::completion_notified();
                tokio::pin!(jobs_n);
                jobs_n.as_mut().enable();
                let peer_n = crate::kernel::peer::completion_notified();
                tokio::pin!(peer_n);
                peer_n.as_mut().enable();
                let changed = shared.sessions.changed();
                let changed_n = changed.notified();
                tokio::pin!(changed_n);
                changed_n.as_mut().enable();
                if crate::kernel::jobs::wake_state(sid) != crate::kernel::jobs::WakeCheck::LiveJobs
                    || shared.sessions.steer_len(sid) > 0
                    || shared.sessions.queue_len(sid) > 0
                    || lease.token.is_cancelled()
                {
                    continue;
                }
                tokio::select! {
                    () = &mut jobs_n => {}
                    () = &mut peer_n => {}
                    () = &mut changed_n => {}
                    () = lease.token.cancelled() => {}
                }
            }
            crate::kernel::jobs::WakeCheck::Quiescent => {
                // B6: re-checked atomically under Sessions -> jobs;
                // a settle raced in since the sample yields Retry.
                match shared.sessions.next_or_finish_if_quiescent(sid, lease.id) {
                    NextStep::Text(text) => next = Some(text),
                    NextStep::Finish => break,
                    NextStep::Retry => {}
                }
            }
        }
    }
}

impl Sessions {
    /// Remember the retention of the latest run started for `sid`:
    /// one daemon may cache Short and Long configs for the same cwd/db,
    /// so a watchdog wake must reuse the session's last-run retention.
    pub(crate) fn record_last_retention(&self, sid: &str, retention: CacheRetention) {
        self.last_retentions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(sid.to_owned(), retention);
    }

    pub(crate) fn last_retention(&self, sid: &str) -> Option<CacheRetention> {
        self.last_retentions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(sid)
            .copied()
    }
}

/// Watchdog (OIR-179 Step 10): when a root session has a pending
/// wake result but no live runner (connection dropped, runner
/// exited in a sampling gap), start a detached wake turn. Child
/// sessions are left to their executor/peer runners; stopped
/// sessions are never woken. Lock order: jobs sample is released
/// before Sessions checks (no nested locks).
pub(crate) async fn wake_watchdog(shared: Arc<Shared>) {
    loop {
        let notified = crate::kernel::jobs::completion_notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        for sid in crate::kernel::jobs::pending_wake_owners() {
            wake_one(&shared, &sid);
        }
        notified.await;
    }
}

fn wake_one(shared: &Arc<Shared>, sid: &str) {
    if shared.sessions.is_running(sid) {
        return;
    }
    let mut found: Option<(String, bool, Arc<Config>)> = None;
    let cached = shared.cached_configs();
    for cfg in &cached {
        if let Ok(store) = shared.store(cfg)
            && let Ok(Some(info)) = store.get_session(sid)
        {
            found = Some((
                info.cwd.clone(),
                info.parent_session.is_empty(),
                cfg.clone(),
            ));
            break;
        }
    }
    let Some((row_cwd, is_root, fallback)) = found else {
        return;
    };
    if !is_root {
        return;
    }
    // L1: same db as the config that found the row, then cwd match.
    // OIR-183 follow-up: prefer the db+cwd config whose retention is
    // the session's last-run retention; else clone the chosen config
    // with that retention. No remembered retention (session never ran
    // in this daemon) keeps the previous first-match behavior.
    let chosen = cached
        .iter()
        .find(|c| c.db == fallback.db && c.cwd.to_string_lossy() == row_cwd)
        .cloned()
        .unwrap_or_else(|| Arc::clone(&fallback));
    let cfg = match shared.sessions.last_retention(sid) {
        None => chosen,
        Some(retention) if chosen.cache_retention == retention => chosen,
        Some(retention) => cached
            .iter()
            .find(|c| {
                c.db == chosen.db
                    && c.cwd.to_string_lossy() == row_cwd
                    && c.cache_retention == retention
            })
            .cloned()
            .unwrap_or_else(|| {
                let mut cfg = (*chosen).clone();
                cfg.cache_retention = retention;
                Arc::new(cfg)
            }),
    };
    if let Ok(lease) = shared.sessions.begin_run_if_not_stopped(sid) {
        tokio::task::spawn_local(run_detached(cfg, shared.clone(), sid.to_owned(), lease));
    }
}
