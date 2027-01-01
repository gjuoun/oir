//! MCP client: config.json mcp-key config and three transports —
//! streamable HTTP, legacy HTTP+SSE and stdio — plus catalog, tools and
//! prompts.
//!
//! Ported from oi `src/plane/mcp.zig` + `src/plane/mcp_http.zig` (legacy
//! initialize handshake only; see docs/features/map.ts).

mod config;
mod protocol;
mod render;
mod rpc;
mod supervisor;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/mcp/tests/mod.rs"]
pub(crate) mod tests;
mod transport;
#[cfg(feature = "tls")]
mod transport_http;
#[cfg(feature = "tls")]
mod transport_sse;
mod transport_stdio;

pub(crate) use config::parse_mcp_value;
pub use config::{McpServerConfig, McpTransport};
pub use protocol::{McpCallResult, McpToolDef, is_mcp_tool_name, parse_wire_name, wire_name};
pub use supervisor::Supervisor;
