//! Frame reader for the ACP stdio connection (split from acp.rs for
//! the 300-line gate): responses resolve pending requests,
//! notifications go to the update channel, and permission requests
//! are answered inline with allow.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use super::acp::Pending;

/// Pick the auto-allow option id: allow_always first, then any
/// allow-kind option, then the first option offered.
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
    find("allow_always")
        .or_else(|| {
            options
                .iter()
                .find(|o| field(o, "kind").is_some_and(|k| k.starts_with("allow")))
                .and_then(|o| field(o, "optionId"))
                .map(ToOwned::to_owned)
        })
        .or_else(|| {
            options
                .first()
                .and_then(|o| field(o, "optionId"))
                .map(ToOwned::to_owned)
        })
}

async fn write_line(writer: &Arc<AsyncMutex<ChildStdin>>, frame: Value) {
    let Ok(mut text) = serde_json::to_string(&frame) else {
        return;
    };
    text.push('\n');
    let mut stdin = writer.lock().await;
    let _ = stdin.write_all(text.as_bytes()).await;
    let _ = stdin.flush().await;
}

/// Frame reader: responses resolve pending requests; notifications go
/// to the update channel; permission requests are answered inline.
pub(super) async fn read_frames(
    stdout: tokio::process::ChildStdout,
    pending: Pending,
    writer: Arc<AsyncMutex<ChildStdin>>,
    tx: mpsc::UnboundedSender<Value>,
    alive: Arc<AtomicBool>,
) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let id = frame.get("id").and_then(Value::as_i64);
        match (method, id) {
            (Some(m), Some(req_id)) if m == "session/request_permission" => {
                let option_id =
                    allow_option_id(&frame["params"]).unwrap_or_else(|| "allow_always".to_owned());
                write_line(
                    &writer,
                    json!({
                        "jsonrpc": "2.0", "id": req_id,
                        "result": { "outcome": { "outcome": "selected", "optionId": option_id } }
                    }),
                )
                .await;
            }
            (Some(m), Some(req_id)) => {
                write_line(
                    &writer,
                    json!({
                        "jsonrpc": "2.0", "id": req_id,
                        "error": { "code": -32601, "message": format!("unsupported client request {m}") }
                    }),
                )
                .await;
            }
            (Some(_), None) => {
                let _ = tx.send(frame);
            }
            (None, Some(req_id)) => {
                let outcome = if let Some(err) = frame.get("error") {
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
