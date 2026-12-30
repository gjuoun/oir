use std::path::Path;

use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::config::McpServerConfig;
use super::protocol::{CALL_TIMEOUT, LIST_TIMEOUT, McpCallResult, McpToolDef, RequestError};
use super::render::{render_prompt, render_prompt_list, render_tool_result};
use super::rpc::connect_server;
use super::transport::Server;

/// Result of connecting one server: its handle plus advertised tools, or an error.
type ConnectOutcome = Result<(Server, Vec<McpToolDef>), String>;

/// Connected MCP servers and their startup catalog snapshot.
pub struct Supervisor {
    servers: Vec<Server>,
    catalog: Vec<McpToolDef>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Supervisor")
            .field(
                "servers",
                &self
                    .servers
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("tools", &self.catalog.len())
            .finish()
    }
}

impl Supervisor {
    /// Connects every configured server concurrently (each handshake bounded by
    /// `CONNECT_TIMEOUT`); a server that fails to connect logs a warning on
    /// stderr and is skipped. Results are merged in config order so the
    /// catalog snapshot stays deterministic.
    pub async fn connect(configs: &[McpServerConfig], cwd: &Path) -> Supervisor {
        let mut tasks = JoinSet::new();
        for (idx, cfg) in configs.iter().enumerate() {
            let cfg = cfg.clone();
            let cwd = cwd.to_path_buf();
            tasks.spawn(async move { (idx, connect_server(&cfg, &cwd).await) });
        }
        let mut results: Vec<Option<ConnectOutcome>> = configs.iter().map(|_| None).collect();
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok((idx, result)) => {
                    if let Some(slot) = results.get_mut(idx) {
                        *slot = Some(result);
                    }
                }
                Err(err) => eprintln!("oir: warning: MCP connect task failed: {err}"),
            }
        }
        let mut servers = Vec::new();
        let mut catalog = Vec::new();
        for result in results.into_iter().flatten() {
            match result {
                Ok((server, tools)) => {
                    catalog.extend(tools);
                    servers.push(server);
                }
                Err(message) => eprintln!("oir: warning: {message}"),
            }
        }
        Supervisor { servers, catalog }
    }

    /// Startup catalog snapshot (fixed for the session).
    pub fn catalog(&self) -> &[McpToolDef] {
        &self.catalog
    }

    /// True when at least one server connected.
    pub fn has_servers(&self) -> bool {
        !self.servers.is_empty()
    }

    pub(super) fn server(&self, name: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.name == name)
    }

    /// Test seam: a supervisor holding just a catalog snapshot.
    #[cfg(test)]
    pub(crate) fn with_catalog_for_test(catalog: Vec<McpToolDef>) -> Supervisor {
        Supervisor {
            servers: Vec::new(),
            catalog,
        }
    }

    /// Calls one MCP tool and renders its result.
    pub async fn call_tool(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<McpCallResult, String> {
        let Some(srv) = self.server(server) else {
            return Err(format!("unknown MCP server \"{server}\""));
        };
        let params = json!({"name": tool, "arguments": arguments});
        let mut conn = srv.conn.lock().await;
        match conn.request("tools/call", params, CALL_TIMEOUT).await {
            Ok(result) => Ok(render_tool_result(&result)),
            Err(RequestError::Rpc { code, message }) => Ok(McpCallResult {
                content: format!("JSON-RPC error {code}: {message}"),
                is_error: true,
            }),
            Err(err) => Err(format!("MCP server {server}: {err}")),
        }
    }

    async fn server_request(
        &self,
        server: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let Some(srv) = self.server(server) else {
            return Err(format!("unknown MCP server \"{server}\""));
        };
        let mut conn = srv.conn.lock().await;
        conn.request(method, params, LIST_TIMEOUT)
            .await
            .map_err(|err| format!("MCP server {server}: {err}"))
    }

    /// prompts/list across every server advertising prompts.
    pub async fn list_prompts(&self) -> Result<String, String> {
        let mut out = String::new();
        let mut errors = Vec::new();
        for srv in &self.servers {
            if !srv.caps.prompts {
                continue;
            }
            match self
                .server_request(&srv.name, "prompts/list", json!({}))
                .await
            {
                Ok(value) => out.push_str(&render_prompt_list(&srv.name, &value)),
                Err(err) => errors.push(err),
            }
        }
        if out.is_empty() && errors.is_empty() {
            out.push_str("No prompts.\n");
        }
        if !errors.is_empty() {
            out.push_str(&format!("note: {}\n", errors.join("; ")));
        }
        Ok(out)
    }

    /// prompts/get, rendering messages[].content[].text.
    pub async fn get_prompt(
        &self,
        server: &str,
        name: &str,
        arguments: Value,
    ) -> Result<String, String> {
        let Some(srv) = self.server(server) else {
            return Err(format!("unknown MCP server \"{server}\""));
        };
        if !srv.caps.prompts {
            return Err(format!("MCP server {server} does not provide prompts"));
        }
        let arguments = if arguments.is_object() {
            arguments
        } else {
            json!({})
        };
        let result = self
            .server_request(
                server,
                "prompts/get",
                json!({"name": name, "arguments": arguments}),
            )
            .await?;
        Ok(render_prompt(&result))
    }
}
