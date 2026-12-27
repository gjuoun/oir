//! Prompt turns and notification draining for AcpConn (split from
//! acp.rs for the 300-line gate): session/prompt collects updates
//! under the same count/byte caps as the reader.

use serde_json::{Value, json};

use super::acp::AcpConn;
use super::acp_reader::{PendingGuard, next_update, push_update};

impl AcpConn {
    /// Discard queued notifications (between turns / after replay).
    pub async fn drain_updates(&self) {
        let mut guard = self.inner.updates.lock().await;
        while let Ok((_, size)) = guard.try_recv() {
            self.inner
                .queued
                .fetch_sub(size, std::sync::atomic::Ordering::Relaxed);
        }
    }

    async fn collect_updates(&self, out: &mut Vec<Value>, bytes: &mut usize) {
        let mut guard = self.inner.updates.lock().await;
        while let Ok((update, size)) = guard.try_recv() {
            self.inner
                .queued
                .fetch_sub(size, std::sync::atomic::Ordering::Relaxed);
            push_update(out, bytes, update);
        }
    }

    /// session/prompt with text messages; returns (result, updates
    /// collected while the turn ran).
    pub async fn prompt(
        &self,
        session_id: &str,
        texts: &[String],
    ) -> Result<(Value, Vec<Value>), String> {
        let id = self
            .inner
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        self.inner
            .pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        let _guard = PendingGuard::new(std::sync::Arc::clone(&self.inner.pending), id);
        let prompt: Vec<Value> = texts
            .iter()
            .map(|t| json!({ "type": "text", "text": t }))
            .collect();
        let frame = json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": session_id, "prompt": prompt }
        });
        self.write_frame(frame).await?;
        let mut updates = Vec::new();
        let mut bytes = 0usize;
        loop {
            tokio::select! {
                resp = &mut rx => {
                    self.collect_updates(&mut updates, &mut bytes).await;
                    let result = resp
                        .map_err(|_| "peer connection closed during prompt".to_owned())??;
                    return Ok((result, updates));
                }
                next = next_update(&self.inner.updates, &self.inner.queued) => {
                    if let Some(update) = next {
                        push_update(&mut updates, &mut bytes, update);
                    } else {
                        // Reader hit EOF: a response that arrived just
                        // before it may still sit on rx.
                        self.collect_updates(&mut updates, &mut bytes).await;
                        return match rx.try_recv() {
                            Ok(resp) => Ok((resp?, updates)),
                            Err(_) => Err("peer connection closed during prompt".to_owned()),
                        };
                    }
                }
            }
        }
    }
}
