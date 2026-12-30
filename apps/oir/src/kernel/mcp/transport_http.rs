use std::time::Duration;

use serde_json::{Value, json};

use super::protocol::{INIT_TIMEOUT, PROTOCOL_VERSION, RequestError};
use super::rpc::{http_status_error, rpc_outcome};
use super::transport::notify_timeout;
use crate::kernel::transport::{CollectError, Collected, post_buffered};

pub(super) struct HttpConn {
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) session_id: Option<String>,
    pub(super) next_id: u64,
}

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
            .map_err(|err| collect_error(err, timeout))
    }

    pub(super) async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        let body = json!({"jsonrpc": "2.0", "method": method});
        let resp = self.post(&body, notify_timeout()).await?;
        let text = String::from_utf8_lossy(&resp.body).into_owned();
        if !(200..300).contains(&resp.status) {
            return Err(http_status_error(resp.status, &text));
        }
        Ok(())
    }

    /// One request; a 404 on our session id means the server forgot the session
    /// (idle sweep, restart): re-initialize once and retry the same request.
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        let had_session = self.session_id.is_some();
        match self.request_once(method, params.clone(), timeout).await {
            Err(RequestError::UnknownSession(_)) if had_session && method != "initialize" => {
                self.reinitialize().await?;
                self.request_once(method, params, timeout).await
            }
            other => other,
        }
    }

    /// Fresh initialize without a session id (MCP: a 404 session is replaced by
    /// starting a new session), then the initialized notification.
    async fn reinitialize(&mut self) -> Result<(), RequestError> {
        self.session_id = None;
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "oir", "version": env!("CARGO_PKG_VERSION")},
        });
        self.request_once("initialize", init, INIT_TIMEOUT).await?;
        self.notify("notifications/initialized").await
    }

    async fn request_once(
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

/// Maps the buffered-POST error taxonomy onto the MCP request error.
pub(super) fn collect_error(err: CollectError, timeout: Duration) -> RequestError {
    match err {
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
    }
}
