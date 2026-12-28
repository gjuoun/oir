//! Hidden `oir mcp-serve` entry: the stdio MCP server a host-mode
//! harness spawns (OIR-157). It is a thin shim — it owns no tools; every
//! `tools/list` / `tools/call` is forwarded to the daemon over the
//! socket named in `OIR_DAEMON_SOCKET`, authenticated by the host token.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::client::daemon::proto::{self, Line, Request, VERSION};
use crate::client::daemon::transport;

struct Shim {
    socket: PathBuf,
    token: String,
    session_id: String,
}

/// Entry point for the hidden `mcp-serve` subcommand.
pub fn run() -> ExitCode {
    let (Ok(socket), Ok(token), Ok(session_id)) = (
        std::env::var("OIR_DAEMON_SOCKET"),
        std::env::var("OIR_HOST_TOKEN"),
        std::env::var("OIR_HOST_SESSION"),
    ) else {
        eprintln!(
            "oir mcp-serve: OIR_DAEMON_SOCKET, OIR_HOST_TOKEN and OIR_HOST_SESSION are required"
        );
        return ExitCode::from(2);
    };
    let shim = Shim {
        socket: PathBuf::from(socket),
        token,
        session_id,
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("oir mcp-serve: runtime: {err}");
            return ExitCode::from(2);
        }
    };
    match shim.serve(&runtime) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("oir mcp-serve: {err}");
            ExitCode::from(1)
        }
    }
}

impl Shim {
    /// Reads newline-delimited JSON-RPC from stdin until EOF.
    fn serve(&self, runtime: &tokio::runtime::Runtime) -> Result<(), String> {
        let stdin = std::io::stdin();
        let mut out = std::io::stdout();
        for line in stdin.lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let Some(id) = message.get("id").cloned() else {
                // Notification (notifications/initialized, cancelled, ...).
                continue;
            };
            let reply = runtime.block_on(self.handle(&message));
            let mut frame = json!({ "jsonrpc": "2.0", "id": id });
            if let Value::Object(map) = reply {
                if let Some(err) = map.get("error") {
                    frame["error"] = err.clone();
                } else {
                    frame["result"] = map.get("result").cloned().unwrap_or(Value::Null);
                }
            }
            writeln!(out, "{frame}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Handles one JSON-RPC request, returning {"result": ...} or {"error": ...}.
    async fn handle(&self, message: &Value) -> Value {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => {
                let version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2025-11-25");
                json!({ "result": {
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "oir", "version": VERSION },
                }})
            }
            // ping, server/discover (agy's pre-initialize probe) and unknown
            // methods: answer an empty result so the harness keeps going.
            "tools/list" => match self
                .daemon(&Request::HostTools {
                    token: self.token.clone(),
                })
                .await
            {
                Ok(Line::HostTools { tools }) => json!({ "result": { "tools": tools } }),
                Ok(other) => json!({ "result": { "tools": [] }, "error": unexpected(&other) }),
                Err(message) => json!({ "error": { "code": -32603, "message": message } }),
            },
            "tools/call" => self.call_tool(&params).await,
            _ => json!({ "result": {} }),
        }
    }

    /// Handles one MCP tools/call: forwards it to the daemon and wraps the
    /// ack text (or the daemon error) as an MCP tool result.
    async fn call_tool(&self, params: &Value) -> Value {
        let Some(tool) = params.get("name").and_then(Value::as_str) else {
            return json!({ "error": { "code": -32602, "message": "tools/call requires a name" } });
        };
        let input = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let request = Request::HostToolCall {
            token: self.token.clone(),
            session_id: self.session_id.clone(),
            tool: tool.to_owned(),
            input,
        };
        let error = match self.daemon(&request).await {
            Ok(Line::HostToolAck { body, .. }) => {
                return json!({ "result": {
                    "content": [{ "type": "text", "text": body }],
                    "isError": false,
                }});
            }
            Ok(Line::Error { message, .. }) | Err(message) => message,
            Ok(other) => {
                return json!({ "error": { "code": -32603, "message": unexpected(&other) } });
            }
        };
        json!({ "result": {
            "content": [{ "type": "text", "text": error }],
            "isError": true,
        }})
    }

    /// One request/response round trip to the daemon socket.
    async fn daemon(&self, request: &Request) -> Result<Line, String> {
        let mut stream = transport::connect(&self.socket)
            .await
            .map_err(|e| format!("connect daemon {}: {e}", self.socket.display()))?;
        let encoded = proto::encode_request(request).map_err(|e| e.to_string())?;
        stream
            .write_all(encoded.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stream.write_all(b"\n").await.map_err(|e| e.to_string())?;
        stream.flush().await.map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            let n = reader
                .read_line(&mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("daemon closed the connection before responding".to_owned());
            }
            let raw = line.trim_end_matches(['\r', '\n']);
            if !raw.is_empty() {
                return proto::decode_line(raw).map_err(|e| e.to_string());
            }
            line.clear();
        }
    }
}

fn unexpected(line: &Line) -> String {
    let kind = match line {
        Line::Error { kind, .. } => format!("{kind:?}"),
        _ => "unexpected".to_owned(),
    };
    format!("unexpected daemon response ({kind})")
}

#[cfg(test)]
#[path = "tests/mcp_serve.rs"]
mod tests;
