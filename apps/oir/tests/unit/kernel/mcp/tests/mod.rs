use super::*;
use std::collections::BTreeMap;
#[path = "../../../support/fixtures.rs"]
pub(crate) mod fixtures;
#[path = "../../../support/mock_http.rs"]
pub(crate) mod mock_http;
pub(crate) use mock_http::read_request;
pub(super) fn catalog_names(sup: &Supervisor) -> Vec<String> {
    sup.catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect()
}
fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}
fn parse(text: &str, env: &BTreeMap<String, String>) -> Result<Vec<McpServerConfig>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    parse_mcp_value(&value, env)
}
use crate::kernel::mcp::tests::fixtures::TempDir as TestDir;
mod config;
#[cfg(feature = "tls")]
mod connect;
#[cfg(feature = "tls")]
pub(crate) mod http;
#[cfg(feature = "tls")]
pub(crate) mod http_mock;
#[cfg(feature = "tls")]
mod http_reinit;
#[cfg(not(feature = "tls"))]
mod lite;
#[cfg(feature = "tls")]
mod resources;
#[cfg(feature = "tls")]
mod sse;
mod stdio;
