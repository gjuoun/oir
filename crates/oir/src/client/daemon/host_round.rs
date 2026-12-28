//! One host round (OIR-160): drives a single ACP session/prompt turn on
//! the harness, streams the translated Lines, and hands the turn state
//! plus the settled outcome back for store persistence.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::kernel::peer::{PeerSession, PeerTemplate, PeerTurnOutcome};

use super::host_kiro::KiroMcpGuard;
use super::host_update::HostTurn;
use super::proto::Line;
use super::session::RunLease;
use super::session_run::runtime_error;

/// Result of one host round: the session to continue with, whether the
/// loop stops, and the translation state / outcome to persist.
pub(crate) struct RoundEnd {
    pub(crate) session: Option<PeerSession>,
    pub(crate) stop: bool,
    pub(crate) turn: HostTurn,
    pub(crate) outcome: Option<PeerTurnOutcome>,
}

/// One host round: streams the harness updates as Lines, then emits the
/// final Result line. `stop` ends the loop on cancel or error.
pub(crate) async fn host_round(
    session: Option<PeerSession>,
    kiro_guard: Option<Arc<KiroMcpGuard>>,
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
            turn: HostTurn::default(),
            outcome: None,
        };
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    let cancel = lease.token.clone();
    let sid_s = sid.to_owned();
    let text_s = text.to_owned();
    let handle = tokio::spawn(async move {
        let guard = kiro_guard;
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
        // try_unwrap succeeds only when the host run that owned this
        // round is gone (client disconnect abort): terminate the child
        // before the guard restores mcp.json and releases the cwd.
        if let Some(guard) = guard
            && let Ok(inner) = Arc::try_unwrap(guard)
        {
            owned.kill_child_wait().await;
            drop(inner);
        }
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
            turn: HostTurn::default(),
            outcome: None,
        };
    };
    let outcome = match res {
        Ok(outcome) => outcome,
        Err(e) => {
            runtime_error(emit, format!("host {}: {e}", template.name));
            return RoundEnd {
                session: Some(session_back),
                stop: true,
                turn,
                outcome: None,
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
        turn,
        outcome: Some(outcome),
    }
}
