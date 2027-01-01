use super::super::rpc::connect_server;
pub(crate) use super::http_mock::{HttpLog, Mock, http_config, start_http_mock};
use super::*;
use serde_json::json;
pub(crate) async fn start_http_mcp_mock(
    with_session: bool,
    force_status: Option<u16>,
    tools_only: bool,
) -> (String, HttpLog, tokio::task::JoinHandle<()>) {
    let mode = match force_status {
        Some(code) => Mock::Force(code),
        None => Mock::Session {
            with_session,
            tools_only,
        },
    };
    start_http_mock(mode).await
}
async fn http_session_mock(with_session: bool) -> (String, HttpLog, tokio::task::JoinHandle<()>) {
    let mode = Mock::Session {
        with_session,
        tools_only: false,
    };
    start_http_mock(mode).await
}
#[tokio::test]
async fn mcp_http_session_and_sse_call() {
    let (url, log, handle) = http_session_mock(true).await;
    let dir = TestDir::new("http-session");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    assert_eq!(catalog_names(&sup), vec!["mcp__web__echo".to_owned()]);
    let __c1 = sup.call_tool("web", "echo", json!({"msg": "hi"}));
    let out = __c1.await.expect("call echo");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
    let entries = log.lock().await.clone();
    let methods: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    let want = [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
    ];
    assert_eq!(methods, want);
    assert_eq!(entries[0].1, "", "initialize goes without a session header");
    assert_eq!(entries[1].1, "test-session");
    assert_eq!(entries[2].1, "test-session", "tools/list echoes session id");
    assert_eq!(entries[3].1, "test-session");
    let literal = entries.iter().all(|e| e.2 == "literal");
    assert!(literal, "configured header sent: {entries:?}");
    handle.abort();
}
#[tokio::test]
async fn mcp_http_without_session_header() {
    let (url, log, handle) = http_session_mock(false).await;
    let dir = TestDir::new("http-no-session");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    assert_eq!(sup.catalog().len(), 1, "{:?}", sup.catalog());
    let __c2 = sup.call_tool("web", "echo", json!({}));
    let out = __c2.await.expect("call without session");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
    let entries = log.lock().await.clone();
    let no_session = entries.iter().all(|e| e.1.is_empty());
    assert!(no_session, "{entries:?}");
    handle.abort();
}
#[tokio::test]
async fn mcp_http_errors() {
    let (url, _log, handle) = http_session_mock(true).await;
    let dir = TestDir::new("http-errors");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    let __c3 = sup.call_tool("web", "rpc_err", json!({}));
    let out = __c3.await.expect("RPC error is a tool error");
    assert!(out.is_error);
    let named = out.content.contains("-32602") && out.content.contains("bad tool");
    assert!(named, "{}", out.content);
    handle.abort();
    let (url401, _log2, handle2) = start_http_mock(Mock::Force(401)).await;
    let err = connect_server(&http_config("web", url401), &dir.0)
        .await
        .err()
        .expect("401 must fail connect");
    let why = err.contains("401") && err.contains("credentials");
    assert!(why, "{err}");
    handle2.abort();
}
