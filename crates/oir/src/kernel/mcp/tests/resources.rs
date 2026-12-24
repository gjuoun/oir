use super::*;
use serde_json::json;

const TOOL_ONLY_FIXTURE: &str = r#"import json, sys
for line in sys.stdin:
    req = json.loads(line)
    m, i = req.get("method"), req.get("id")
    if m == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}}
    elif m == "tools/list":
        r = {"tools": []}
    else:
        if i is not None: r = {}
        else: continue
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": i, "result": r}) + "\n"); sys.stdout.flush()
"#;

#[tokio::test]
async fn mcp_resources_list_read_and_errors() {
    let dir = TestDir::new("resources");
    let script = dir.write_fixture();
    let cfg = stdio_config("echo", &script, vec![]);
    let sup = Supervisor::connect(&[cfg], &dir.0).await;

    let list = sup
        .list_resources(Some("echo"))
        .await
        .expect("list resources");
    assert!(list.contains("echo://note"), "{list}");
    let all = sup.list_resources(None).await.expect("list all resources");
    assert!(all.contains("[echo] echo://note"), "{all}");

    let read = sup
        .read_resource("echo", "echo://note")
        .await
        .expect("read resource");
    assert!(read.contains("fixture-note"), "{read}");

    let unknown = sup.list_resources(Some("nope")).await.unwrap_err();
    assert!(unknown.contains("unknown MCP server \"nope\""), "{unknown}");
    let unknown = sup.read_resource("nope", "echo://note").await.unwrap_err();
    assert!(unknown.contains("unknown MCP server \"nope\""), "{unknown}");

    let tscript = dir.0.join("tools_only.py");
    std::fs::write(&tscript, TOOL_ONLY_FIXTURE).expect("write tool-only fixture");
    let only = Supervisor::connect(&[stdio_config("tools", &tscript, vec![])], &dir.0).await;
    let err = only.list_resources(Some("tools")).await.unwrap_err();
    assert!(err.contains("does not provide resources"), "{err}");
    let err = only.read_resource("tools", "x://y").await.unwrap_err();
    assert!(err.contains("does not provide resources"), "{err}");
}

#[tokio::test]
async fn mcp_prompts_list_and_get() {
    let dir = TestDir::new("prompts");
    let script = dir.write_fixture();
    let cfg = stdio_config("echo", &script, vec![]);
    let sup = Supervisor::connect(&[cfg], &dir.0).await;

    let list = sup.list_prompts().await.expect("list prompts");
    assert!(list.contains("greet"), "{list}");
    let text = sup
        .get_prompt("echo", "greet", json!({"who": "world"}))
        .await
        .expect("get prompt");
    assert!(text.contains("greet world"), "{text}");

    let unknown = sup
        .get_prompt("nope", "greet", json!({}))
        .await
        .unwrap_err();
    assert!(unknown.contains("unknown MCP server \"nope\""), "{unknown}");

    let tscript = dir.0.join("tools_only.py");
    std::fs::write(&tscript, TOOL_ONLY_FIXTURE).expect("write tool-only fixture");
    let only = Supervisor::connect(&[stdio_config("tools", &tscript, vec![])], &dir.0).await;
    let err = only
        .get_prompt("tools", "greet", json!({}))
        .await
        .unwrap_err();
    assert!(err.contains("does not provide prompts"), "{err}");
}
