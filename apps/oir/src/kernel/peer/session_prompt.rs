//! Shared ACP prompt round core (split from session.rs for the 300-line
//! gate): streams updates to a callback while collecting them, and
//! settles a cancelled turn with session/cancel + grace + hard kill.

use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::acp::AcpConn;
use super::acp_reader::push_update;

/// What one prompt round produced.
pub(super) struct PromptRound {
    /// Prompt response (empty object when the round was cancelled).
    pub result: Value,
    /// Every update the round saw (bounded by push_update caps).
    pub updates: Vec<Value>,
    /// True when cancellation settled the round.
    pub cancelled: bool,
}

enum Settled {
    Done(Value),
    Cancelled,
}

/// One session/prompt round: forwards each update to `on_update`, keeps
/// a bounded copy, and turns cancellation into session/cancel + grace +
/// kill. `grace` is the window the harness gets to settle after cancel.
pub(super) async fn prompt_with_cancel(
    conn: &AcpConn,
    session_id: &str,
    texts: &[String],
    cancel: &CancellationToken,
    grace: Duration,
    on_update: &mut (dyn FnMut(&Value) + Send),
) -> Result<PromptRound, String> {
    let mut updates = Vec::new();
    let mut bytes = 0usize;
    let mut sink = |update: Value| {
        on_update(&update);
        push_update(&mut updates, &mut bytes, update);
    };
    let outcome = run_round(conn, session_id, texts, cancel, grace, &mut sink).await;
    drop(sink);
    match outcome? {
        Settled::Done(result) => Ok(PromptRound {
            result,
            updates,
            cancelled: false,
        }),
        Settled::Cancelled => Ok(PromptRound {
            result: json!({}),
            updates,
            cancelled: true,
        }),
    }
}

async fn run_round(
    conn: &AcpConn,
    session_id: &str,
    texts: &[String],
    cancel: &CancellationToken,
    grace: Duration,
    on_update: &mut (dyn FnMut(Value) + Send),
) -> Result<Settled, String> {
    let mut fut = Box::pin(conn.prompt_stream(session_id, texts, on_update));
    let settled = tokio::select! {
        outcome = &mut fut => Some(outcome),
        () = cancel.cancelled() => None,
    };
    if let Some(outcome) = settled {
        return match outcome {
            Ok(result) => Ok(Settled::Done(result)),
            // The child died because of a cancel that won the race:
            // still report cancelled, and make sure it is dead.
            Err(_) if cancel.is_cancelled() => {
                conn.kill_child();
                Ok(Settled::Cancelled)
            }
            // Protocol errors (bad frame, killed reader) leave a possibly
            // live child: make sure it is gone.
            Err(e) => {
                conn.kill_child();
                Err(e)
            }
        };
    }
    let deadline = tokio::time::Instant::now() + grace;
    // A cancel write that times out may have left a half frame on stdin
    // (the write future was dropped before write_frame could kill the
    // child): force-kill instead of waiting.
    if tokio::time::timeout(grace, conn.cancel(session_id))
        .await
        .is_err()
    {
        drop(fut);
        conn.kill_child();
        conn.drain_updates().await;
        return Ok(Settled::Cancelled);
    }
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if let Ok(outcome) = tokio::time::timeout(remaining, &mut fut).await {
        match outcome {
            Ok(result) => Ok(Settled::Done(result)),
            // The harness closed the connection instead of answering
            // after session/cancel: still cancelled.
            Err(_) if cancel.is_cancelled() => {
                conn.kill_child();
                Ok(Settled::Cancelled)
            }
            Err(e) => {
                conn.kill_child();
                Err(e)
            }
        }
    } else {
        // Release the prompt future before touching the update queue: a
        // suspended prompt holds that queue's lock, so draining with it
        // alive would deadlock this task.
        drop(fut);
        conn.kill_child();
        conn.drain_updates().await;
        Ok(Settled::Cancelled)
    }
}
