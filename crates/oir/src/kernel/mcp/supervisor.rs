use std::path::Path;

use serde_json::{Value, json};

use super::config::McpServerConfig;
use super::protocol::{CALL_TIMEOUT, LIST_TIMEOUT, McpCallResult, McpToolDef, RequestError};
use super::render::{
    render_prompt, render_prompt_list, render_resource_contents, render_resource_list,
    render_tool_result,
};
use super::rpc::connect_server;
use super::transport::Server;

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
    /// Connects every configured server; a server that fails to connect logs a
    /// warning on stderr and is skipped.
    pub async fn connect(configs: &[McpServerConfig], cwd: &Path) -> Supervisor {
        let mut servers = Vec::new();
        let mut catalog = Vec::new();
        for cfg in configs {
            match connect_server(cfg, cwd).await {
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

    /// resources/list for one server, or every server advertising resources.
    pub async fn list_resources(&self, server: Option<&str>) -> Result<String, String> {
        if let Some(name) = server {
            let Some(srv) = self.server(name) else {
                return Err(format!("unknown MCP server \"{name}\""));
            };
            if !srv.caps.resources {
                return Err(format!("MCP server {name} does not provide resources"));
            }
            let listed = self
                .server_request(name, "resources/list", json!({}))
                .await?;
            return Ok(render_resource_list(&[(name.to_owned(), listed)]));
        }
        let mut listed = Vec::new();
        let mut errors = Vec::new();
        for srv in &self.servers {
            if !srv.caps.resources {
                continue;
            }
            match self
                .server_request(&srv.name, "resources/list", json!({}))
                .await
            {
                Ok(value) => listed.push((srv.name.clone(), value)),
                Err(err) => errors.push(err),
            }
        }
        if listed.is_empty() && errors.is_empty() {
            return Ok("No resources.\n".to_owned());
        }
        let mut out = render_resource_list(&listed);
        if !errors.is_empty() {
            out.push_str(&format!("note: {}\n", errors.join("; ")));
        }
        Ok(out)
    }

    /// resources/read for one URI.
    pub async fn read_resource(&self, server: &str, uri: &str) -> Result<String, String> {
        let Some(srv) = self.server(server) else {
            return Err(format!("unknown MCP server \"{server}\""));
        };
        if !srv.caps.resources {
            return Err(format!("MCP server {server} does not provide resources"));
        }
        let result = self
            .server_request(server, "resources/read", json!({"uri": uri}))
            .await?;
        Ok(render_resource_contents(&result))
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
