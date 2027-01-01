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
    let __g0 = connect_server(&cfg, &dir.0).await.err();
    let err = __g0.expect("HTTP MCP must fail without the tls feature");
    let __a = err.contains("tls");
    assert!(__a, "error names the disabled feature: {err}");
}
