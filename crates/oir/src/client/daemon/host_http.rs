//! Loopback HTTP MCP endpoint for host mode (OIR-157): the daemon binds
//! 127.0.0.1:0 and serves minimal HTTP/1.1 on `/mcp` so an ACP harness can
//! reach the six delegation tools as a streamable HTTP MCP server.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::server::append_log;
use super::shared::Shared;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Stable `Mcp-Session-Id` returned to the harness (echoed back, ignored).
pub(super) const SESSION_ID: &str = "oir-host";

impl Shared {
    /// Loopback address of the daemon HTTP MCP endpoint, once bound.
    pub(crate) fn http_mcp_addr(&self) -> Option<SocketAddr> {
        self.http_mcp_addr.get().copied()
    }

    /// Records the bound loopback address of the HTTP MCP endpoint.
    pub(crate) fn set_http_mcp_addr(&self, addr: SocketAddr) {
        let _ = self.http_mcp_addr.set(addr);
    }
}

/// Accepts loopback connections until the daemon runtime shuts down.
pub(crate) async fn serve(listener: TcpListener, shared: Arc<Shared>, log: PathBuf) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let shared = Arc::clone(&shared);
                let log = log.clone();
                tokio::task::spawn_local(async move {
                    if let Err(err) = handle_connection(stream, &shared).await {
                        append_log(&log, &format!("host http: {err}"));
                    }
                });
            }
            Err(err) => append_log(&log, &format!("host http accept failed: {err}")),
        }
    }
}

/// One parsed HTTP/1.1 request (header names lowercased).
struct HttpRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Minimal HTTP response written with `Connection: close`.
pub(super) struct HttpResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    pub(super) fn json(status: u16, reason: &'static str, value: &Value) -> Self {
        Self {
            status,
            reason,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    pub(super) fn empty(status: u16, reason: &'static str) -> Self {
        Self {
            status,
            reason,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub(super) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

async fn handle_connection(mut stream: TcpStream, shared: &Arc<Shared>) -> Result<(), String> {
    let request = match read_request(&mut stream).await {
        Ok(Some(request)) => request,
        Ok(None) => return Ok(()),
        Err(err) => {
            let response = HttpResponse::json(400, "Bad Request", &json!({ "error": err }));
            return write_response(&mut stream, response).await;
        }
    };
    let response = route(&request, shared).await;
    write_response(&mut stream, response).await
}

/// Reads headers up to `\r\n\r\n` then the content-length body (bounded).
async fn read_request(stream: &mut TcpStream) -> Result<Option<HttpRequest>, String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        let n = stream.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_head_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err("request headers too large".to_owned());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]);
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().unwrap_or_default().split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default();
    let path = target.split('?').next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let content_length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err("request body too large".to_owned());
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > MAX_BODY_BYTES {
            return Err("request body too large".to_owned());
        }
    }
    body.truncate(content_length);
    Ok(Some(HttpRequest {
        method,
        path,
        headers,
        body,
    }))
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

async fn route(request: &HttpRequest, shared: &Arc<Shared>) -> HttpResponse {
    if request.path != "/mcp" {
        return HttpResponse::json(404, "Not Found", &json!({ "error": "not found" }));
    }
    match request.method.as_str() {
        "POST" => post_mcp(request, shared).await,
        "DELETE" => HttpResponse::json(200, "OK", &json!({})).header("Mcp-Session-Id", SESSION_ID),
        _ => method_not_allowed(),
    }
}

fn method_not_allowed() -> HttpResponse {
    HttpResponse::json(
        405,
        "Method Not Allowed",
        &json!({ "error": "method not allowed" }),
    )
    .header("Allow", "POST, DELETE")
}

async fn post_mcp(request: &HttpRequest, shared: &Arc<Shared>) -> HttpResponse {
    let token = request
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if token.is_empty() || shared.host.get(token).is_none() {
        return HttpResponse::json(
            401,
            "Unauthorized",
            &json!({ "error": "missing or unknown bearer token" }),
        );
    }
    let body: Value = match serde_json::from_slice(&request.body) {
        Ok(body) => body,
        Err(err) => {
            return HttpResponse::json(
                400,
                "Bad Request",
                &json!({ "error": format!("invalid JSON body: {err}") }),
            );
        }
    };
    super::host_http_rpc::respond(&body, shared, token).await
}

async fn write_response(stream: &mut TcpStream, response: HttpResponse) -> Result<(), String> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, response.reason);
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        response.body.len()
    ));
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(&response.body)
        .await
        .map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "tests/host_http.rs"]
mod tests;
