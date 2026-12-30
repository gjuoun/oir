//! Without the `tls` feature, an HTTP MCP server is rejected with an explicit error.

use super::super::rpc::connect_server;
use super::{McpServerConfig, McpTransport, TestDir};

#[tokio::test]
async fn lite_tls_disabled_mcp_http_errors() {
    let dir = TestDir::new("lite-http");
    let cfg = McpServerConfig {
        name: "web".to_owned(),
        transport: McpTransport::Http {
            url: "https://example.com/mcp".to_owned(),
            headers: vec![],
        },
    };
    let err = connect_server(&cfg, &dir.0)
        .await
        .err()
        .expect("HTTP MCP must fail without the tls feature");
    assert!(
        err.contains("tls"),
        "error names the disabled feature: {err}"
    );
}
