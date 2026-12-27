//! Frame reader for the ACP stdio connection (split from acp.rs for
//! the 300-line gate): responses resolve pending requests,
//! notifications go to the update channel, and permission requests
//! are answered through the dedicated writer channel.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use super::acp::{Pending, Updates};

/// Frames longer than this are dropped instead of buffered forever.
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Pick the auto-allow option id: allow_always first, then any
/// allow-kind option. None when the request offers no allow option.
fn allow_option_id(params: &Value) -> Option<String> {
    fn field<'a>(o: &'a Value, key: &str) -> Option<&'a str> {
        o.get(key).and_then(Value::as_str)
    }
    let options = params.get("options")?.as_array()?;
    let find = |want: &str| {
        options
            .iter()
            .find(|o| field(o, "kind") == Some(want) || field(o, "optionId") == Some(want))
            .and_then(|o| field(o, "optionId"))
            .map(ToOwned::to_owned)
    };
    find("allow_always").or_else(|| {
        options
            .iter()
            .find(|o| field(o, "kind").is_some_and(|k| k.starts_with("allow")))
            .and_then(|o| field(o, "optionId"))
            .map(ToOwned::to_owned)
    })
}

/// Frame reader: responses resolve pending requests; notifications go
/// to the update channel; permission requests are answered by sending
/// a reply frame to the writer task (never writing inline, so a full
/// stdin pipe cannot stall stdout consumption).
pub(super) async fn read_frames(
    stdout: ChildStdout,
    pending: Pending,
    replies: mpsc::UnboundedSender<Value>,
    tx: mpsc::UnboundedSender<Value>,
    alive: Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(stdout);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.len() > MAX_FRAME_BYTES {
            continue;
        }
        // Invalid UTF-8 bytes are replaced instead of ending the loop:
        // one bad frame must not kill a live harness connection.
        let line = String::from_utf8_lossy(&buf);
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let id = frame.get("id").filter(|v| !v.is_null()).cloned();
        match (method, id) {
            (Some(m), Some(req_id)) => {
                let reply = if m == "session/request_permission" {
                    let outcome = allow_option_id(&frame["params"]).map_or_else(
                        || json!({ "outcome": "cancelled" }),
                        |option_id| json!({ "outcome": "selected", "optionId": option_id }),
                    );
                    json!({ "jsonrpc": "2.0", "id": req_id, "result": { "outcome": outcome } })
                } else {
                    json!({
                        "jsonrpc": "2.0", "id": req_id,
                        "error": { "code": -32601, "message": format!("unsupported client request {m}") }
                    })
                };
                let _ = replies.send(reply);
            }
            (Some(_), None) => {
                let _ = tx.send(frame);
            }
            (None, Some(req_id)) => {
                let Some(req_id) = req_id.as_i64() else {
                    continue;
                };
                let outcome = if let Some(err) = frame.get("error").filter(|v| !v.is_null()) {
                    let msg = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("peer request failed");
                    Err(msg.to_owned())
                } else {
                    Ok(frame.get("result").cloned().unwrap_or(Value::Null))
                };
                if let Ok(mut map) = pending.lock()
                    && let Some(sender) = map.remove(&req_id)
                {
                    let _ = sender.send(outcome);
                }
            }
            (None, None) => {}
        }
    }
    alive.store(false, Ordering::SeqCst);
    if let Ok(mut map) = pending.lock() {
        for (_, sender) in map.drain() {
            let _ = sender.send(Err("peer process exited".to_owned()));
        }
    }
}

/// Removes the pending entry when the awaiting future is dropped.
pub(super) struct PendingGuard {
    pending: Pending,
    id: i64,
}

impl PendingGuard {
    /// Arm the guard: dropping it removes the pending entry.
    pub(super) fn new(pending: Pending, id: i64) -> PendingGuard {
        PendingGuard { pending, id }
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.pending.lock() {
            map.remove(&self.id);
        }
    }
}

pub(super) async fn write_frame_locked(
    writer: &Arc<AsyncMutex<ChildStdin>>,
    frame: &Value,
) -> Result<(), String> {
    let mut line = serde_json::to_string(frame).map_err(|e| format!("encode ACP frame: {e}"))?;
    line.push('\n');
    let mut stdin = writer.lock().await;
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("write ACP frame: {e}"))?;
    stdin
        .flush()
        .await
        .map_err(|e| format!("flush ACP frame: {e}"))
}

pub(super) async fn next_update(updates: &Updates) -> Option<Value> {
    let mut guard = updates.lock().await;
    guard.recv().await
}
