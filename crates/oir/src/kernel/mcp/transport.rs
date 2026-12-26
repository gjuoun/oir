use std::time::Duration;

use serde_json::Value;
#[cfg(feature = "tls")]
use serde_json::json;

#[cfg(feature = "tls")]
use super::protocol::LIST_TIMEOUT;
use super::protocol::RequestError;
#[cfg(feature = "tls")]
use super::rpc::http_status_error;
#[cfg(feature = "tls")]
use super::rpc::rpc_outcome;
#[cfg(feature = "tls")]
use crate::kernel::transport::{CollectError, Collected, post_buffered};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct McpCaps {
    pub(super) tools: bool,
    pub(super) prompts: bool,
}

pub(super) struct Server {
    pub(super) name: String,
    pub(super) caps: McpCaps,
    pub(super) conn: tokio::sync::Mutex<ServerConn>,
}

pub(super) enum ServerConn {
    #[cfg(feature = "tls")]
    Http(HttpConn),
}

impl ServerConn {
    #[cfg_attr(not(feature = "tls"), allow(clippy::unused_async))]
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        match self {
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.request(method, params, timeout).await,
            #[cfg(not(feature = "tls"))]
            _ => {
                let _ = (method, params, timeout);
                Err(RequestError::Transport(
                    "HTTP transport requires the `tls` feature".to_owned(),
                ))
            }
        }
    }

    #[cfg_attr(not(feature = "tls"), allow(clippy::unused_async))]
    pub(super) async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        match self {
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.notify(method).await,
            #[cfg(not(feature = "tls"))]
            _ => {
                let _ = method;
                Err(RequestError::Transport(
                    "HTTP transport requires the `tls` feature".to_owned(),
                ))
            }
        }
    }
}

#[cfg(feature = "tls")]
pub(super) struct HttpConn {
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) session_id: Option<String>,
    pub(super) next_id: u64,
}

#[cfg(feature = "tls")]
impl HttpConn {
    async fn post(&mut self, body: &Value, timeout: Duration) -> Result<Collected, RequestError> {
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            (
                "accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
        ];
        headers.extend(self.headers.iter().cloned());
        if let Some(session) = &self.session_id {
            headers.push(("mcp-session-id".to_owned(), session.clone()));
        }
        let payload = body.to_string();
        post_buffered(&self.url, &headers, payload.as_bytes(), timeout)
            .await
            .map_err(|err| match err {
                CollectError::Timeout => {
                    RequestError::Transport(format!("timed out after {}s", timeout.as_secs()))
                }
                CollectError::ReadTimeout => RequestError::Transport(format!(
                    "timed out after {}s reading response",
                    timeout.as_secs()
                )),
                CollectError::Failed(msg) => RequestError::Transport(msg),
                CollectError::ReadFailed(msg) => {
                    RequestError::Transport(format!("read response failed: {msg}"))
                }
            })
    }

    async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        let body = json!({"jsonrpc": "2.0", "method": method});
        let resp = self.post(&body, LIST_TIMEOUT).await?;
        let text = String::from_utf8_lossy(&resp.body).into_owned();
        if !(200..300).contains(&resp.status) {
            return Err(http_status_error(resp.status, &text));
        }
        Ok(())
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let resp = self.post(&body, timeout).await?;
        let content_type = resp
            .header("content-type")
            .unwrap_or("")
            .to_ascii_lowercase();
        if method == "initialize"
            && let Some(session) = resp
                .header("mcp-session-id")
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        {
            self.session_id = Some(session);
        }
        let text = String::from_utf8_lossy(&resp.body).into_owned();
        if !(200..300).contains(&resp.status) {
            return Err(http_status_error(resp.status, &text));
        }
        let mut messages: Vec<Value> = Vec::new();
        if content_type.starts_with("text/event-stream") {
            let mut parser = crate::kernel::transport::SseParser::new();
            let collect = |data: &str, messages: &mut Vec<Value>| {
                if let Ok(value) = serde_json::from_str::<Value>(data) {
                    messages.push(value);
                }
            };
            parser.feed(text.as_bytes(), |ev| collect(&ev.data, &mut messages));
            parser.finish(|ev| collect(&ev.data, &mut messages));
        } else if !text.trim().is_empty() {
            let value: Value = serde_json::from_str(&text).map_err(|err| {
                RequestError::Transport(format!("invalid JSON from server: {err}"))
            })?;
            match value {
                Value::Array(items) => messages.extend(items),
                other => messages.push(other),
            }
        }
        for msg in &messages {
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                return rpc_outcome(msg);
            }
        }
        Err(RequestError::Transport(format!(
            "no response to {method} (id {id})"
        )))
    }
}
