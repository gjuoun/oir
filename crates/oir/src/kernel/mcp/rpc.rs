use std::path::Path;
use std::process::Stdio;
#[cfg(feature = "tls")]
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::BufReader;

use super::config::{McpServerConfig, McpTransport};
use super::protocol::{
    INIT_TIMEOUT, LEGACY_VERSIONS, LIST_TIMEOUT, McpToolDef, PROTOCOL_VERSION, RequestError,
};
#[cfg(feature = "tls")]
use super::transport::HttpConn;
use super::transport::{McpCaps, Server, ServerConn, StdioConn};

#[cfg(feature = "tls")]
pub(super) fn http_status_error(code: u16, text: &str) -> RequestError {
    if code == 401 {
        return RequestError::Transport(
            "rejected its credentials (HTTP 401); check the headers in the config.json mcp key"
                .to_owned(),
        );
    }
    RequestError::Transport(format!("HTTP {code}: {}", first_line(text)))
}

pub(super) fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    line.chars().take(300).collect()
}

pub(super) fn rpc_outcome(msg: &Value) -> Result<Value, RequestError> {
    if let Some(err) = msg.get("error").filter(|v| !v.is_null()) {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        return Err(RequestError::Rpc { code, message });
    }
    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
}

pub(super) async fn connect_server(
    cfg: &McpServerConfig,
    cwd: &Path,
) -> Result<(Server, Vec<McpToolDef>), String> {
    let mut conn = match &cfg.transport {
        McpTransport::Stdio { command, args, env } => {
            let mut cmd = tokio::process::Command::new(command);
            cmd.args(args)
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            if !env.is_empty() {
                cmd.envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
            let mut child = cmd.spawn().map_err(|err| {
                format!("MCP server {} cannot start ({command}): {err}", cfg.name)
            })?;
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| format!("MCP server {}: no stdin pipe", cfg.name))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| format!("MCP server {}: no stdout pipe", cfg.name))?;
            ServerConn::Stdio(StdioConn {
                child,
                stdin,
                stdout: BufReader::new(stdout),
                next_id: 1,
            })
        }
        McpTransport::Http { url, headers } => {
            #[cfg(feature = "tls")]
            {
                let client = reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(30))
                    .build()
                    .map_err(|err| {
                        format!("MCP server {}: client build failed: {err}", cfg.name)
                    })?;
                ServerConn::Http(HttpConn {
                    client,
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
    };
    let init = json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "oir", "version": env!("CARGO_PKG_VERSION")},
    });
    let init_result = conn
        .request("initialize", init, INIT_TIMEOUT)
        .await
        .map_err(|err| format!("MCP server {} failed to initialize: {err}", cfg.name))?;
    let version = init_result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !version.is_empty() && !LEGACY_VERSIONS.contains(&version) {
        return Err(format!(
            "MCP server {} speaks protocol version \"{version}\"; oir supports 2025-11-25, 2025-06-18 and 2025-03-26",
            cfg.name
        ));
    }
    let caps = parse_caps(&init_result);
    conn.notify("notifications/initialized")
        .await
        .map_err(|err| format!("MCP server {}: {err}", cfg.name))?;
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
            let Some(name) = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let input_schema = item
                .get("inputSchema")
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or_else(|| json!({"type": "object"}));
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
            resources: caps.contains_key("resources"),
            prompts: caps.contains_key("prompts"),
        },
        None => McpCaps {
            tools: true,
            resources: false,
            prompts: false,
        },
    }
}
