//! Legacy HTTP+SSE transport: a long-lived GET holds the event stream,
//! the `endpoint` event names the POST URL, JSON-RPC responses arrive
//! back on the stream matched by id.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::protocol::RequestError;
use super::rpc::{http_status_error, rpc_outcome};
use super::transport::notify_timeout;
use super::transport_http::collect_error;
use crate::kernel::transport::{Collected, SseEvent, get_stream, post_buffered};

/// One item from the background SSE reader task; `Err` is terminal.
type EventRx = mpsc::UnboundedReceiver<Result<SseEvent, String>>;

pub(super) struct SseConn {
    url: String,
    headers: Vec<(String, String)>,
    endpoint: Option<String>,
    next_id: u64,
    events: Option<EventRx>,
    reader: Option<tokio::task::JoinHandle<()>>,
    cancel: CancellationToken,
    broken: Option<String>,
}

impl Drop for SseConn {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
    }
}

impl SseConn {
    pub(super) fn new(url: String, headers: Vec<(String, String)>) -> Self {
        Self {
            url,
            headers,
            endpoint: None,
            next_id: 1,
            events: None,
            reader: None,
            cancel: CancellationToken::new(),
            broken: None,
        }
    }

    fn ensure_reader(&mut self) {
        if self.events.is_some() {
            return;
        }
        let (tx, rx) = mpsc::unbounded_channel();
        self.events = Some(rx);
        let mut headers = vec![("accept".to_owned(), "text/event-stream".to_owned())];
        headers.extend(self.headers.iter().cloned());
        let url = self.url.clone();
        let cancel = self.cancel.clone();
        self.reader = Some(tokio::spawn(async move {
            let result = get_stream(&url, &headers, &cancel, |event| {
                let _ = tx.send(Ok(event.clone()));
            })
            .await;
            let message = match result {
                Ok(()) => "SSE stream ended".to_owned(),
                Err(err) => format!("SSE stream failed: {err}"),
            };
            let _ = tx.send(Err(message));
        }));
    }

    async fn recv(&mut self) -> Option<Result<SseEvent, String>> {
        match self.events.as_mut() {
            Some(rx) => rx.recv().await,
            None => None,
        }
    }

    /// Waits for the `endpoint` event (once) and returns the POST URL.
    async fn ensure_endpoint(&mut self, timeout: Duration) -> Result<String, RequestError> {
        if let Some(endpoint) = &self.endpoint {
            return Ok(endpoint.clone());
        }
        if let Some(broken) = &self.broken {
            return Err(RequestError::Transport(broken.clone()));
        }
        self.ensure_reader();
        let wait = async {
            loop {
                match self.recv().await {
                    Some(Ok(event)) if event.name.as_deref() == Some("endpoint") => {
                        return Ok(event.data.trim().to_owned());
                    }
                    Some(Ok(_)) => {}
                    Some(Err(message)) => return Err(message),
                    None => return Err("SSE stream closed".to_owned()),
                }
            }
        };
        match tokio::time::timeout(timeout, wait).await {
            Ok(Ok(endpoint)) => {
                let resolved = resolve_endpoint(&self.url, &endpoint);
                self.endpoint = Some(resolved.clone());
                Ok(resolved)
            }
            Ok(Err(message)) => {
                let full = format!(
                    "legacy SSE connection to {} failed before endpoint event: {message}",
                    self.url
                );
                self.broken = Some(full.clone());
                Err(RequestError::Transport(full))
            }
            Err(_) => Err(RequestError::Transport(format!(
                "timed out after {}s waiting for endpoint event from SSE server {}",
                timeout.as_secs(),
                self.url
            ))),
        }
    }

    async fn post(&mut self, body: &Value, timeout: Duration) -> Result<Collected, RequestError> {
        let endpoint = self.ensure_endpoint(timeout).await?;
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            (
                "accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
        ];
        headers.extend(self.headers.iter().cloned());
        let payload = body.to_string();
        post_buffered(&endpoint, &headers, payload.as_bytes(), timeout)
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

    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        if let Some(broken) = &self.broken {
            return Err(RequestError::Transport(broken.clone()));
        }
        // Resolve the endpoint first so its wait gets the full timeout.
        self.ensure_endpoint(timeout).await?;
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let resp = self.post(&body, timeout).await?;
        let text = String::from_utf8_lossy(&resp.body).into_owned();
        if !(200..300).contains(&resp.status) {
            return Err(http_status_error(resp.status, &text));
        }
        let wait = async {
            loop {
                match self.recv().await {
                    Some(Ok(event)) => {
                        if event.name.as_deref() == Some("endpoint") {
                            let resolved = resolve_endpoint(&self.url, event.data.trim());
                            self.endpoint = Some(resolved);
                            continue;
                        }
                        if let Ok(value) = serde_json::from_str::<Value>(&event.data)
                            && value.get("id").and_then(Value::as_u64) == Some(id)
                        {
                            return Ok(value);
                        }
                    }
                    Some(Err(message)) => return Err(message),
                    None => {
                        return Err("SSE stream closed".to_owned());
                    }
                }
            }
        };
        match tokio::time::timeout(timeout, wait).await {
            Ok(Ok(value)) => rpc_outcome(&value),
            Ok(Err(message)) => {
                let full = format!(
                    "SSE stream closed while waiting for {method} response (id {id}): {message}"
                );
                self.broken = Some(full.clone());
                Err(RequestError::Transport(full))
            }
            Err(_) => Err(RequestError::Transport(format!(
                "timed out after {}s waiting for {method} response (id {id}) from SSE server",
                timeout.as_secs()
            ))),
        }
    }
}

/// Resolves an `endpoint` event value against the SSE GET URL: absolute
/// URLs pass through, root-relative paths keep scheme+authority, and
/// plain relative paths resolve against the GET path's directory.
pub(super) fn resolve_endpoint(base: &str, endpoint: &str) -> String {
    let lower = endpoint.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return endpoint.to_owned();
    }
    let Some(idx) = base.find("://") else {
        return endpoint.to_owned();
    };
    let scheme = &base[..idx];
    let rest = &base[idx + 3..];
    let (authority, path) = match rest.find('/') {
        Some(pos) => (&rest[..pos], &rest[pos..]),
        None => (rest, "/"),
    };
    if endpoint.starts_with('/') {
        return format!("{scheme}://{authority}{endpoint}");
    }
    if endpoint.starts_with('?') {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        return format!("{scheme}://{authority}{path}{endpoint}");
    }
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let dir_end = path.rfind('/').map_or(1, |pos| pos + 1);
    format!("{scheme}://{authority}{}{endpoint}", &path[..dir_end])
}
