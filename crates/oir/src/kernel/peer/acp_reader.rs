//! Frame reader for the ACP stdio connection (split from acp.rs for
//! the 300-line gate): responses resolve pending requests,
//! notifications go to the update channel, and permission requests
//! are answered through the dedicated writer channel.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use super::acp::{Pending, Updates};

/// Frames longer than this abort the connection instead of buffering
/// forever; the reader never holds more than this many bytes.
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Bound on one stdin frame write (lock + write + flush).
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Caps on the update notifications kept for one prompt turn.
const MAX_TURN_UPDATES: usize = 20_000;
const MAX_TURN_BYTES: usize = 16 * 1024 * 1024;
/// Byte budget for notifications buffered in the channel between turns.
pub(super) const UPDATE_QUEUE_BYTES: usize = 16 * 1024 * 1024;

/// Push one update into a turn buffer within the count and byte caps.
pub(super) fn push_update(updates: &mut Vec<Value>, bytes: &mut usize, update: Value) {
    if updates.len() >= MAX_TURN_UPDATES {
        return;
    }
    let n = update.to_string().len();
    if *bytes + n > MAX_TURN_BYTES {
        return;
    }
    *bytes += n;
    updates.push(update);
}

/// Pick the auto-allow option id by `kind` only: allow_always first,
/// then any allow-kind option. None when the request offers no allow
/// option (the reply is then "cancelled", never a blind first pick).
pub(super) fn allow_option_id(params: &Value) -> Option<String> {
    fn id_of(o: &Value) -> Option<String> {
        // Bound the id we echo back into the reply queue.
        o.get("optionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .map(ToOwned::to_owned)
    }
    fn kind_of(o: &Value) -> Option<&str> {
        o.get("kind").and_then(Value::as_str)
    }
    let options = params.get("options")?.as_array()?;
    let mut fallback = None;
    for o in options {
        let Some(kind) = kind_of(o) else {
            continue;
        };
        if !kind.starts_with("allow") {
            continue;
        }
        let Some(id) = id_of(o) else {
            continue;
        };
        if kind == "allow_always" {
            return Some(id);
        }
        if fallback.is_none() {
            fallback = Some(id);
        }
    }
    fallback
}

/// Render a JSON-RPC error frame for the awaiting request. Some
/// harnesses (kiro) put the real cause in error.data.details behind a
/// generic message ("Internal error"); keep it (bounded) instead of
/// dropping it.
fn response_error(err: &Value) -> String {
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("peer request failed");
    let data = err.get("data").filter(|v| !v.is_null());
    let detail = data
        .and_then(|d| d.get("details").filter(|v| !v.is_null()))
        .or(data);
    let Some(detail) = detail else {
        return msg.to_owned();
    };
    let text = detail
        .as_str()
        .map_or_else(|| detail.to_string(), ToOwned::to_owned);
    let text: String = text.chars().take(1000).collect();
    if text.is_empty() {
        msg.to_owned()
    } else {
        format!("{msg}: {text}")
    }
}

/// Frame reader: responses resolve pending requests; session/update
/// notifications go to the bounded update channel; permission requests
/// are answered by sending a reply frame to the writer task (never
/// writing inline, so a full stdin pipe cannot stall stdout
/// consumption). An oversized frame (newline or not), an invalid JSON
/// frame, or a writer that stopped consuming replies ends the
/// connection immediately with a clear error for every pending request.
pub(super) async fn read_frames(
    stdout: ChildStdout,
    pending: Pending,
    replies: mpsc::Sender<Value>,
    tx: mpsc::Sender<(Value, usize)>,
    queued: Arc<AtomicUsize>,
    alive: Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(stdout);
    let mut buf: Vec<u8> = Vec::new();
    let mut failure = "peer process exited".to_owned();
    'frames: loop {
        buf.clear();
        let mut eof = false;
        loop {
            let chunk = match reader.fill_buf().await {
                Ok([]) => {
                    eof = true;
                    break;
                }
                Ok(chunk) => chunk,
                Err(e) => {
                    failure = format!("peer stdout read failed: {e}");
                    break 'frames;
                }
            };
            let newline = chunk.iter().position(|b| *b == b'\n');
            let take = newline.map_or(chunk.len(), |i| i + 1);
            if buf.len() + take > MAX_FRAME_BYTES {
                // Too large with or without a newline: abort right away
                // so a stalled/streaming child cannot hang the caller.
                failure = format!("peer frame exceeds {MAX_FRAME_BYTES} bytes");
                break 'frames;
            }
            buf.extend_from_slice(&chunk[..take]);
            reader.consume(take);
            if newline.is_some() {
                break;
            }
        }
        if buf.is_empty() {
            break;
        }
        // Invalid UTF-8 bytes are replaced instead of ending the loop:
        // one bad byte must not kill a live harness connection.
        let line = String::from_utf8_lossy(&buf);
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            failure = "peer sent an invalid JSON frame".to_owned();
            break;
        };
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let id = frame.get("id").filter(|v| !v.is_null()).cloned();
        // Bound the id we echo back: a huge string id would otherwise
        // ride through the 64-slot reply queue at full size.
        if let Some(id) = &id
            && !id.is_number()
            && id.as_str().is_none_or(|s| s.len() > 128)
        {
            failure = "peer sent an invalid request id".to_owned();
            break 'frames;
        }
        match (method, id) {
            (Some(m), Some(req_id)) => {
                let reply = if m == "session/request_permission" {
                    let outcome = allow_option_id(&frame["params"]).map_or_else(
                        || json!({ "outcome": "cancelled" }),
                        |option_id| json!({ "outcome": "selected", "optionId": option_id }),
                    );
                    json!({ "jsonrpc": "2.0", "id": req_id, "result": { "outcome": outcome } })
                } else {
                    let short: String = m.chars().take(64).collect();
                    json!({
                        "jsonrpc": "2.0", "id": req_id,
                        "error": { "code": -32601, "message": format!("unsupported client request {short}") }
                    })
                };
                if let Err(e) = replies.try_send(reply) {
                    failure = match e {
                        mpsc::error::TrySendError::Full(_) => {
                            "peer stopped reading stdin (reply queue full)".to_owned()
                        }
                        mpsc::error::TrySendError::Closed(_) => {
                            "peer reply writer stopped".to_owned()
                        }
                    };
                    break 'frames;
                }
            }
            (Some(m), None) => {
                // Only session/update notifications reach the turn
                // buffer, under a count cap and a byte budget.
                if m == "session/update" {
                    let size = buf.len();
                    // Reserve the budget before sending so a consumer
                    // cannot fetch_sub before this add (underflow).
                    let reserved = queued
                        .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                            cur.checked_add(size).filter(|&n| n <= UPDATE_QUEUE_BYTES)
                        })
                        .is_ok();
                    if reserved && tx.try_send((frame, size)).is_err() {
                        queued.fetch_sub(size, Ordering::Release);
                    }
                }
            }
            (None, Some(req_id)) => {
                let Some(req_id) = req_id.as_i64() else {
                    continue;
                };
                let outcome = if let Some(err) = frame.get("error").filter(|v| !v.is_null()) {
                    Err(response_error(err))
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
        if eof {
            break;
        }
    }
    alive.store(false, Ordering::SeqCst);
    if let Ok(mut map) = pending.lock() {
        for (_, sender) in map.drain() {
            let _ = sender.send(Err(failure.clone()));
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
    let write = async {
        let mut stdin = writer.lock().await;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("write ACP frame: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("flush ACP frame: {e}"))
    };
    match tokio::time::timeout(WRITE_TIMEOUT, write).await {
        Ok(result) => result,
        Err(_) => Err("timed out writing ACP frame".to_owned()),
    }
}

pub(super) async fn next_update(updates: &Updates, queued: &AtomicUsize) -> Option<Value> {
    let mut guard = updates.lock().await;
    let (value, size) = guard.recv().await?;
    queued.fetch_sub(size, Ordering::Relaxed);
    Some(value)
}
