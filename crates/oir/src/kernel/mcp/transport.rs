use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

#[cfg(feature = "tls")]
use super::protocol::LIST_TIMEOUT;
use super::protocol::RequestError;
#[cfg(feature = "tls")]
use super::rpc::http_status_error;
use super::rpc::rpc_outcome;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct McpCaps {
    pub(super) tools: bool,
    pub(super) resources: bool,
    pub(super) prompts: bool,
}

pub(super) struct Server {
    pub(super) name: String,
    pub(super) caps: McpCaps,
    pub(super) conn: tokio::sync::Mutex<ServerConn>,
}

pub(super) enum ServerConn {
    Stdio(StdioConn),
    #[cfg(feature = "tls")]
    Http(HttpConn),
}

impl ServerConn {
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        match self {
            ServerConn::Stdio(conn) => conn.request(method, params, timeout).await,
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.request(method, params, timeout).await,
        }
    }

    pub(super) async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        match self {
            ServerConn::Stdio(conn) => conn.notify(method).await,
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.notify(method).await,
        }
    }
}

pub(super) struct StdioConn {
    pub(super) child: Child,
    pub(super) stdin: ChildStdin,
    pub(super) stdout: BufReader<ChildStdout>,
    pub(super) next_id: u64,
}

impl StdioConn {
    async fn write_message(&mut self, msg: &Value) -> Result<(), RequestError> {
        let mut line = serde_json::to_string(msg)
            .map_err(|err| RequestError::Transport(format!("encode failed: {err}")))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|err| RequestError::Transport(format!("write failed: {err}")))?;
        self.stdin
            .flush()
            .await
            .map_err(|err| RequestError::Transport(format!("flush failed: {err}")))?;
        Ok(())
    }

    async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        self.write_message(&json!({"jsonrpc": "2.0", "method": method}))
            .await
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write_message(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await?;
        match tokio::time::timeout(timeout, self.read_response(method, id)).await {
            Ok(result) => result,
            Err(_) => Err(RequestError::Transport(format!(
                "timed out after {}s waiting for {method}",
                timeout.as_secs()
            ))),
        }
    }

    async fn read_response(&mut self, method: &str, id: u64) -> Result<Value, RequestError> {
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .await
                .map_err(|err| RequestError::Transport(format!("read failed: {err}")))?;
            if n == 0 {
                let status = match self.child.try_wait() {
                    Ok(Some(status)) => format!(" ({status})"),
                    _ => String::new(),
                };
                return Err(RequestError::Transport(format!(
                    "process closed stdout{status} while waiting for {method}"
                )));
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let msg: Value = serde_json::from_str(line).map_err(|err| {
                RequestError::Transport(format!("invalid JSON from server: {err}"))
            })?;
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return rpc_outcome(&msg);
        }
    }
}

#[cfg(feature = "tls")]
pub(super) struct HttpConn {
    pub(super) client: reqwest::Client,
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) session_id: Option<String>,
    pub(super) next_id: u64,
}

#[cfg(feature = "tls")]
impl HttpConn {
    async fn post(
        &mut self,
        body: &Value,
        timeout: Duration,
    ) -> Result<reqwest::Response, RequestError> {
        let mut builder = self
            .client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string());
        for (name, value) in &self.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(session) = &self.session_id {
            builder = builder.header("mcp-session-id", session.as_str());
        }
        match tokio::time::timeout(timeout, builder.send()).await {
            Ok(Ok(resp)) => Ok(resp),
            Ok(Err(err)) => Err(RequestError::Transport(format!("request failed: {err}"))),
            Err(_) => Err(RequestError::Transport(format!(
                "timed out after {}s",
                timeout.as_secs()
            ))),
        }
    }

    async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        let body = json!({"jsonrpc": "2.0", "method": method});
        let resp = self.post(&body, LIST_TIMEOUT).await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(http_status_error(status.as_u16(), &text));
        }
        let _ = resp.text().await;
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
        let status = resp.status();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if method == "initialize"
            && let Some(session) = resp
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
                .filter(|s| !s.is_empty())
        {
            self.session_id = Some(session.to_owned());
        }
        let text = match tokio::time::timeout(timeout, resp.text()).await {
            Ok(Ok(text)) => text,
            Ok(Err(err)) => {
                return Err(RequestError::Transport(format!(
                    "read response failed: {err}"
                )));
            }
            Err(_) => {
                return Err(RequestError::Transport(format!(
                    "timed out after {}s reading response",
                    timeout.as_secs()
                )));
            }
        };
        if !status.is_success() {
            return Err(http_status_error(status.as_u16(), &text));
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
