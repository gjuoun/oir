use super::http::{Mock, http_config, start_http_mock};
use super::*;
use serde_json::json;
#[tokio::test]
async fn mcp_prompts_list_and_get() {
    let session = Mock::Session {
        with_session: false,
        tools_only: false,
    };
    let (url, _log, _handle) = start_http_mock(session).await;
    let dir = TestDir::new("prompts");
    let sup = Supervisor::connect(&[http_config("echo", url)], &dir.0).await;
    let list = sup.list_prompts().await.expect("list prompts");
    assert!(list.contains("greet"), "{list}");
    let __c1 = sup.get_prompt("echo", "greet", json!({"who": "world"}));
    let text = __c1.await.expect("get prompt");
    assert!(text.contains("greet world"), "{text}");
    let __c2 = sup.get_prompt("nope", "greet", json!({}));
    let unknown = __c2.await.unwrap_err();
    assert!(unknown.contains("unknown MCP server \"nope\""), "{unknown}");
    let tools_only = Mock::Session {
        with_session: false,
        tools_only: true,
    };
    let (url2, _log2, _handle2) = start_http_mock(tools_only).await;
    let only = Supervisor::connect(&[http_config("tools", url2)], &dir.0).await;
    let __c3 = only.get_prompt("tools", "greet", json!({}));
    let err = __c3.await.unwrap_err();
    assert!(err.contains("does not provide prompts"), "{err}");
}
