use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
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

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("oir-mcp-test-{}-{nanos}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create test dir");
        Self(dir)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

mod config;
#[cfg(feature = "tls")]
mod connect;
#[cfg(feature = "tls")]
pub(crate) mod http;
#[cfg(feature = "tls")]
mod http_reinit;
#[cfg(not(feature = "tls"))]
mod lite;
#[cfg(feature = "tls")]
mod resources;
#[cfg(feature = "tls")]
mod sse;
mod stdio;
