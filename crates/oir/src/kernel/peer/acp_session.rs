//! High-level ACP session lifecycle calls (split from acp.rs for the
//! 300-line gate): initialize, session/new, session/load, session/cancel.

use std::path::Path;

use serde_json::{Value, json};

use super::acp::AcpConn;

impl AcpConn {
    /// initialize handshake (protocolVersion 1).
    pub async fn initialize(&self) -> Result<Value, String> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientInfo": { "name": "oir", "version": env!("CARGO_PKG_VERSION") },
                "clientCapabilities": {}
            }),
        )
        .await
    }

    /// session/new {cwd, mcpServers}; returns (sessionId, configOptions).
    /// Peers pass `&[]`; host mode passes the oir HTTP MCP entry.
    pub async fn new_session(
        &self,
        cwd: &Path,
        mcp_servers: &[Value],
    ) -> Result<(String, Value), String> {
        let result = self
            .request(
                "session/new",
                json!({ "cwd": cwd.to_string_lossy(), "mcpServers": mcp_servers }),
            )
            .await?;
        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("session/new result missing sessionId: {result}"))?
            .to_owned();
        let config_options = result
            .get("configOptions")
            .cloned()
            .unwrap_or_else(|| json!([]));
        self.drain_updates().await;
        Ok((session_id, config_options))
    }

    /// session/load {sessionId, cwd, mcpServers}; Err when the harness
    /// refuses. Host mode reloads with the same HTTP MCP entry as session/new.
    pub async fn load_session(
        &self,
        session_id: &str,
        cwd: &Path,
        mcp_servers: &[Value],
    ) -> Result<Value, String> {
        let result = self
            .request(
                "session/load",
                json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": mcp_servers }),
            )
            .await?;
        // session/load replays history as notifications; drop them so
        // they cannot leak into the next prompt's report/usage.
        self.drain_updates().await;
        Ok(result)
    }

    /// session/cancel notification for the session's current turn.
    pub async fn cancel(&self, session_id: &str) -> Result<(), String> {
        self.notify("session/cancel", json!({ "sessionId": session_id }))
            .await
    }
}
