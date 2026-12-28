//! Prompt turns and notification draining for AcpConn (split from
//! acp.rs for the 300-line gate): session/prompt collects updates
//! under the same count/byte caps as the reader; host mode streams them.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::acp::{AcpConn, SteerSlot};
use super::acp_reader::{PendingGuard, next_update, push_update};

/// Response of one session/prompt request.
type PromptRx = oneshot::Receiver<Result<Value, String>>;

/// One prompt response forwarded into the running round.
struct PromptResult {
    id: i64,
    /// Steer text when this response belongs to a steer prompt.
    steer: Option<String>,
    res: Result<Value, String>,
}

/// Clears the connection's steer mailbox when the round ends.
struct SteerGuard {
    slot: SteerSlot,
    tx: mpsc::UnboundedSender<String>,
}

impl Drop for SteerGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.slot.lock()
            && slot.as_ref().is_some_and(|cur| cur.same_channel(&self.tx))
        {
            *slot = None;
        }
    }
}

impl AcpConn {
    /// Discard queued notifications (between turns / after replay).
    pub async fn drain_updates(&self) {
        let _ = self.take_queued().await;
    }

    /// Takes every queued notification, releasing its queue budget.
    async fn take_queued(&self) -> Vec<Value> {
        let mut guard = self.inner.updates.lock().await;
        let mut out = Vec::new();
        while let Ok((update, size)) = guard.try_recv() {
            self.inner.queued.fetch_sub(size, Ordering::Relaxed);
            out.push(update);
        }
        out
    }

    /// Send one session/prompt request; returns (id, response receiver).
    async fn send_prompt(
        &self,
        session_id: &str,
        texts: &[String],
    ) -> Result<(i64, PromptRx), String> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        let prompt: Vec<Value> = texts
            .iter()
            .map(|t| json!({ "type": "text", "text": t }))
            .collect();
        let frame = json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": session_id, "prompt": prompt }
        });
        if let Err(e) = self.write_frame(frame).await {
            if let Ok(mut map) = self.inner.pending.lock() {
                map.remove(&id);
            }
            return Err(e);
        }
        Ok((id, rx))
    }

    /// Forward one prompt's response into `result_tx` from its own task,
    /// so the round can watch the active prompt and any steers at once.
    fn forward_prompt(
        &self,
        id: i64,
        rx: PromptRx,
        steer: Option<String>,
        result_tx: &mpsc::UnboundedSender<PromptResult>,
    ) {
        let guard = PendingGuard::new(Arc::clone(&self.inner.pending), id);
        let result_tx = result_tx.clone();
        tokio::spawn(async move {
            let res = match rx.await {
                Ok(res) => res,
                Err(_) => Err("peer connection closed during prompt".to_owned()),
            };
            drop(guard);
            let _ = result_tx.send(PromptResult { id, steer, res });
        });
    }

    /// session/prompt streaming: each update is handed to `on_update` as
    /// it arrives; returns the prompt result (stopReason, usage).
    ///
    /// While the round runs, a text handed to [AcpConn::steer] goes out
    /// as a second session/prompt on the same session (ACP has no steer
    /// method). A harness that hands the turn over ends the earlier
    /// prompt first and keeps the round open until the steer prompt's
    /// response arrives; a harness that refuses the second prompt (an
    /// error response) has the text re-sent as the next prompt of the
    /// same round once the active prompt settles.
    pub async fn prompt_stream(
        &self,
        session_id: &str,
        texts: &[String],
        on_update: &mut (dyn FnMut(Value) + Send),
    ) -> Result<Value, String> {
        let (steer_tx, mut steer_rx) = mpsc::unbounded_channel::<String>();
        if let Ok(mut slot) = self.inner.steer.lock() {
            *slot = Some(steer_tx.clone());
        }
        let _steer_guard = SteerGuard {
            slot: Arc::clone(&self.inner.steer),
            tx: steer_tx,
        };
        let (result_tx, mut result_rx) = mpsc::unbounded_channel::<PromptResult>();
        let (first_id, first_rx) = self.send_prompt(session_id, texts).await?;
        self.forward_prompt(first_id, first_rx, None, &result_tx);
        let mut active_id = Some(first_id);
        let mut steer_in_flight: usize = 0;
        let mut deferred: VecDeque<String> = VecDeque::new();
        loop {
            let mut settled: Option<Value> = None;
            tokio::select! {
                msg = result_rx.recv() => {
                    let Some(PromptResult { id, steer, res }) = msg else { continue };
                    if let Some(text) = steer {
                        steer_in_flight -= 1;
                        match res {
                            Ok(_) if active_id.is_some() || steer_in_flight > 0 => {}
                            Ok(result) => settled = Some(result),
                            Err(e) if active_id.is_none() => return Err(e),
                            // Refused steer (e.g. busy): run it as the next
                            // prompt once the active prompt settles.
                            Err(_) => deferred.push_back(text),
                        }
                    } else if active_id == Some(id) {
                        match res {
                            Ok(_) if steer_in_flight > 0 => active_id = None,
                            Ok(result) => settled = Some(result),
                            Err(e) => return Err(e),
                        }
                    }
                }
                text = steer_rx.recv() => {
                    let Some(text) = text else { continue };
                    let (id, rx) = self
                        .send_prompt(session_id, std::slice::from_ref(&text))
                        .await?;
                    self.forward_prompt(id, rx, Some(text), &result_tx);
                    steer_in_flight += 1;
                }
                next = next_update(&self.inner.updates, &self.inner.queued) => {
                    if let Some(update) = next {
                        on_update(update);
                        continue;
                    }
                    // Reader hit EOF: a response that arrived just before
                    // it may still be on its way through result_rx.
                    for update in self.take_queued().await {
                        on_update(update);
                    }
                    return eof_result(&mut result_rx).await;
                }
            }
            let Some(result) = settled else { continue };
            // A steer that landed as the round settled becomes the next
            // prompt of this round instead of being dropped.
            while let Ok(text) = steer_rx.try_recv() {
                deferred.push_back(text);
            }
            if let Some(next) = deferred.pop_front() {
                let (id, rx) = self.send_prompt(session_id, &[next]).await?;
                self.forward_prompt(id, rx, None, &result_tx);
                active_id = Some(id);
                continue;
            }
            for update in self.take_queued().await {
                on_update(update);
            }
            return Ok(result);
        }
    }

    /// session/prompt with text messages; returns (result, updates
    /// collected while the turn ran).
    pub async fn prompt(
        &self,
        session_id: &str,
        texts: &[String],
    ) -> Result<(Value, Vec<Value>), String> {
        let mut updates = Vec::new();
        let mut bytes = 0usize;
        let result = self
            .prompt_stream(session_id, texts, &mut |update| {
                push_update(&mut updates, &mut bytes, update);
            })
            .await?;
        Ok((result, updates))
    }
}

/// Result after the reader hit EOF: take the response that may still be
/// queued (the reader fails every pending request on exit, so this
/// resolves quickly), else report the closed connection.
async fn eof_result(
    result_rx: &mut mpsc::UnboundedReceiver<PromptResult>,
) -> Result<Value, String> {
    let msg = match result_rx.try_recv() {
        Ok(msg) => Some(msg),
        Err(_) => tokio::time::timeout(Duration::from_millis(200), result_rx.recv())
            .await
            .ok()
            .flatten(),
    };
    match msg {
        Some(PromptResult { res, .. }) => res,
        None => Err("peer connection closed during prompt".to_owned()),
    }
}
