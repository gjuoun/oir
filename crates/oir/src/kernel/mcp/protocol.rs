use std::time::Duration;

use serde_json::Value;

pub(super) const PROTOCOL_VERSION: &str = "2025-11-25";
pub(super) const LEGACY_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
pub(super) const INIT_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const LIST_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// One tool advertised by an MCP server.
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolDef {
    pub server: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Rendered result of an MCP tools/call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallResult {
    pub content: String,
    pub is_error: bool,
}

#[derive(Debug)]
pub(super) enum RequestError {
    Transport(String),
    Rpc { code: i64, message: String },
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::Transport(message) => write!(f, "{message}"),
            RequestError::Rpc { code, message } => {
                write!(f, "JSON-RPC error {code}: {message}")
            }
        }
    }
}

/// Built-in tool names for MCP resources (oi `plane.zig`).
pub const LIST_RESOURCES_TOOL: &str = "list_mcp_resources";
pub const READ_RESOURCE_TOOL: &str = "read_mcp_resource";

/// True for the MCP resource tool names.
pub fn is_resource_tool_name(name: &str) -> bool {
    name == LIST_RESOURCES_TOOL || name == READ_RESOURCE_TOOL
}

/// True for names in the MCP tool namespace (`mcp__...`).
pub fn is_mcp_tool_name(name: &str) -> bool {
    name.starts_with("mcp__")
}

/// Wire name of an MCP tool: `mcp__<server>__<tool>`.
pub fn wire_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

/// Splits `mcp__<server>__<tool>` (server names exclude `_`, config validation).
pub fn parse_wire_name(full: &str) -> Option<(&str, &str)> {
    let rest = full.strip_prefix("mcp__")?;
    let idx = rest.find("__")?;
    if idx == 0 || idx + 2 >= rest.len() {
        return None;
    }
    Some((&rest[..idx], &rest[idx + 2..]))
}
