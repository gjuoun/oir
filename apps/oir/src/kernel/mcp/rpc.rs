use crate::kernel::wire::json::{ival, sown, sval, sval_opt};
use std::path::Path;

use serde_json::{Value, json};

use super::config::{McpServerConfig, McpTransport};
use super::protocol::RequestError;
use super::protocol::{
    CONNECT_TIMEOUT, INIT_TIMEOUT, LEGACY_VERSIONS, LIST_TIMEOUT, McpToolDef, PROTOCOL_VERSION,
};
use super::transport::ServerConn;
use super::transport::{McpCaps, Server};
#[cfg(feature = "tls")]
use super::transport_http::HttpConn;
#[cfg(feature = "tls")]
use super::transport_sse::SseConn;
use super::transport_stdio::StdioConn;

#[cfg(feature = "tls")]
pub(super) fn http_status_error(code: u16, text: &str) -> RequestError {
    if code == 401 {
        return RequestError::Transport(
            "rejected its credentials (HTTP 401); check the headers in the config.json mcp key"
                .to_owned(),
        );
    }
    if code == 404 {
        return RequestError::UnknownSession(format!("HTTP 404: {}", first_line(text)));
    }
    RequestError::Transport(format!("HTTP {code}: {}", first_line(text)))
}

/// The shared JSON-RPC request envelope for every transport.
pub(super) fn rpc_request_body(id: u64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// The `initialize` params every HTTP-family transport sends.
pub(super) fn init_params() -> Value {
    json!({
        "protocolVersion":PROTOCOL_VERSION, "capabilities":{},
        "clientInfo":{"name":"oir","version":env!("CARGO_PKG_VERSION")},
    })
}

#[cfg(feature = "tls")]
pub(super) fn check_http_status(status: u16, text: &str) -> Result<(), RequestError> {
    if !(200..300).contains(&status) {
        return Err(http_status_error(status, text));
    }
    Ok(())
}

pub(super) fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    line.chars().take(300).collect()
}

pub(super) fn rpc_outcome(msg: &Value) -> Result<Value, RequestError> {
    if let Some(err) = msg.get("error").filter(|v| !v.is_null()) {
        let code = ival(err, "code");
        let message = sown(err, "message");
        return Err(RequestError::Rpc { code, message });
    }
    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
}

/// Connects one server; the whole handshake is capped at `CONNECT_TIMEOUT`
/// so a slow or silent server cannot stall the first turn past that bound.
pub(super) async fn connect_server(
    cfg: &McpServerConfig,
    cwd: &Path,
) -> Result<(Server, Vec<McpToolDef>), String> {
    match tokio::time::timeout(CONNECT_TIMEOUT, connect_handshake(cfg, cwd)).await {
        Ok(result) => result,
        Err(_) => Err(format!(
            "MCP server {} timed out after {}s connecting",
            cfg.name,
            CONNECT_TIMEOUT.as_secs()
        )),
    }
}

async fn connect_handshake(
    cfg: &McpServerConfig,
    cwd: &Path,
) -> Result<(Server, Vec<McpToolDef>), String> {
    let mut conn: ServerConn = match &cfg.transport {
        McpTransport::Stdio { command, args, env } => {
            let conn = StdioConn::spawn(command, args, env, cwd)
                .map_err(|err| format!("MCP server {}: {err}", cfg.name))?;
            ServerConn::Stdio(conn)
        }
        McpTransport::Http { url, headers } => {
            #[cfg(feature = "tls")]
            {
                ServerConn::Http(HttpConn {
                    url: url.clone(),
                    headers: headers.clone(),
                    session_id: None,
                    next_id: 1,
                })
            }
            #[cfg(not(feature = "tls"))]
            {
                let _ = headers;
                return Err(format!(
                    "MCP server {}: HTTP transport ({url}) requires the `tls` feature (disabled in this build)",
                    cfg.name
                ));
            }
        }
        McpTransport::Sse { url, headers } => {
            #[cfg(feature = "tls")]
            {
                ServerConn::Sse(SseConn::new(url.clone(), headers.clone()))
            }
            #[cfg(not(feature = "tls"))]
            {
                let _ = headers;
                return Err(format!(
                    "MCP server {}: SSE transport ({url}) requires the `tls` feature (disabled in this build)",
                    cfg.name
                ));
            }
        }
    };
    let init = init_params();
    let init_result = conn
        .request("initialize", init, INIT_TIMEOUT)
        .await
        .map_err(|err| format!("MCP server {} failed to initialize: {err}", cfg.name))?;
    let version = sval(&init_result, "protocolVersion");
    if !version.is_empty() && !LEGACY_VERSIONS.contains(&version) {
        return Err(format!(
            "MCP server {} speaks protocol version \"{version}\"; oir supports 2025-11-25, 2025-06-18 and 2025-03-26",
            cfg.name
        ));
    }
    let caps = parse_caps(&init_result);
    let __c1 = conn.notify("notifications/initialized").await;
    __c1.map_err(|err| format!("MCP server {}: {err}", cfg.name))?;
    let mut tools = Vec::new();
    if caps.tools {
        let listed = conn
            .request("tools/list", json!({}), LIST_TIMEOUT)
            .await
            .map_err(|err| format!("MCP server {} tools/list failed: {err}", cfg.name))?;
        for item in listed
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(name) = sval_opt(item, "name").filter(|s| !s.is_empty()) else {
                continue;
            };
            let description = sown(item, "description");
            let __c2 = item.get("inputSchema").filter(|v| v.is_object());
            let input_schema = __c2.cloned().unwrap_or_else(|| json!({"type": "object"}));
            tools.push(McpToolDef {
                server: cfg.name.clone(),
                name: name.to_owned(),
                description,
                input_schema,
            });
        }
    }
    Ok((
        Server {
            name: cfg.name.clone(),
            caps,
            conn: tokio::sync::Mutex::new(conn),
        },
        tools,
    ))
}

/// Capabilities from the initialize result; servers that advertise nothing
/// still get asked for tools (oi parity).
pub(super) fn parse_caps(init: &Value) -> McpCaps {
    match init.get("capabilities").and_then(Value::as_object) {
        Some(caps) => McpCaps {
            tools: caps.contains_key("tools"),
            prompts: caps.contains_key("prompts"),
        },
        None => McpCaps {
            tools: true,
            prompts: false,
        },
    }
}
