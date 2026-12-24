//! MCP client: mcp.json config, stdio/HTTP transports, catalog, tools, resources, prompts.
//!
//! Ported from oi `src/plane/mcp.zig` + `src/plane/mcp_http.zig` (legacy
//! initialize handshake only; see docs/features/map.ts).

mod config;
mod protocol;
mod render;
mod rpc;
mod supervisor;
#[cfg(test)]
pub(crate) mod tests;
mod transport;

pub(crate) use config::parse_mcp_value;
pub use config::{McpServerConfig, McpTransport};
#[cfg(test)]
pub(crate) use config::{load_mcp_json, parse_mcp_json};
pub use protocol::{
    LIST_RESOURCES_TOOL, McpCallResult, McpToolDef, READ_RESOURCE_TOOL, is_mcp_tool_name,
    is_resource_tool_name, parse_wire_name, wire_name,
};
pub use supervisor::Supervisor;
