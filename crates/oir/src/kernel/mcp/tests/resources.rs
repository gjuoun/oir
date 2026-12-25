use super::http::{http_config, start_http_mcp_mock};
use super::*;
use serde_json::json;

#[tokio::test]
async fn mcp_resources_list_read_and_errors() {
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let dir = TestDir::new("resources");
    let sup = Supervisor::connect(&[http_config("echo", url)], &dir.0).await;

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

    let (url2, _log2, _handle2) = start_http_mcp_mock(false, None, true).await;
    let only = Supervisor::connect(&[http_config("tools", url2)], &dir.0).await;
    let err = only.list_resources(Some("tools")).await.unwrap_err();
    assert!(err.contains("does not provide resources"), "{err}");
    let err = only.read_resource("tools", "x://y").await.unwrap_err();
    assert!(err.contains("does not provide resources"), "{err}");
}

#[tokio::test]
async fn mcp_prompts_list_and_get() {
    let (url, _log, _handle) = start_http_mcp_mock(false, None, false).await;
    let dir = TestDir::new("prompts");
    let sup = Supervisor::connect(&[http_config("echo", url)], &dir.0).await;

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

    let (url2, _log2, _handle2) = start_http_mcp_mock(false, None, true).await;
    let only = Supervisor::connect(&[http_config("tools", url2)], &dir.0).await;
    let err = only
        .get_prompt("tools", "greet", json!({}))
        .await
        .unwrap_err();
    assert!(err.contains("does not provide prompts"), "{err}");
}
