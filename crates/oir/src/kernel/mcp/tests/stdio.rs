use super::*;
use serde_json::json;

#[test]
fn mcp_stdio_wire_names() {
    assert_eq!(wire_name("echo", "echo"), "mcp__echo__echo");
    assert_eq!(parse_wire_name("mcp__echo__echo"), Some(("echo", "echo")));
    assert_eq!(
        parse_wire_name("mcp__my-server__a__b"),
        Some(("my-server", "a__b"))
    );
    assert_eq!(parse_wire_name("read"), None);
    assert_eq!(parse_wire_name("mcp__echo__"), None);
    assert_eq!(parse_wire_name("mcp____tool"), None);
}

#[tokio::test]
async fn mcp_stdio_catalog_and_call() {
    let dir = TestDir::new("stdio-catalog");
    let script = dir.write_fixture();
    let cfg = stdio_config("echo", &script, vec![]);
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    let names: Vec<String> = sup
        .catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect();
    assert!(names.contains(&"mcp__echo__echo".to_owned()), "{names:?}");
    let echo = sup
        .catalog()
        .iter()
        .find(|t| t.name == "echo")
        .expect("echo tool");
    assert_eq!(echo.description, "Echo a message back");
    assert_eq!(echo.input_schema["required"][0], "msg");
    let noargs = sup
        .catalog()
        .iter()
        .find(|t| t.name == "noargs")
        .expect("noargs tool");
    assert_eq!(noargs.input_schema, json!({"type": "object"}));

    let out = sup
        .call_tool("echo", "echo", json!({"msg": "hi"}))
        .await
        .expect("call echo");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("echo: hi"), "{}", out.content);

    let err = sup
        .call_tool("echo", "no-such-tool", json!({}))
        .await
        .expect("RPC error is a tool error");
    assert!(err.is_error, "{err:?}");
    assert!(err.content.contains("JSON-RPC error"), "{}", err.content);
}

#[tokio::test]
async fn mcp_stdio_env_and_skipped_server() {
    let dir = TestDir::new("stdio-env");
    let script = dir.write_fixture();
    let bad = McpServerConfig {
        name: "missing".to_owned(),
        transport: McpTransport::Stdio {
            command: "oir-no-such-mcp-binary".to_owned(),
            args: vec![],
            env: vec![],
        },
    };
    let good = stdio_config(
        "echo",
        &script,
        vec![("ECHO_API_TOKEN".to_owned(), "tok-1".to_owned())],
    );
    let sup = Supervisor::connect(&[bad, good], &dir.0).await;
    assert!(sup.has_servers());
    assert!(
        sup.catalog().iter().all(|t| t.server == "echo"),
        "{:?}",
        sup.catalog()
    );
    assert!(sup.server("missing").is_none());
    let out = sup
        .call_tool("echo", "whoami", json!({}))
        .await
        .expect("whoami");
    assert!(out.content.contains("tok-1"), "{}", out.content);

    let unknown = sup
        .call_tool("missing", "whoami", json!({}))
        .await
        .unwrap_err();
    assert!(unknown.contains("unknown MCP server"), "{unknown}");
}
