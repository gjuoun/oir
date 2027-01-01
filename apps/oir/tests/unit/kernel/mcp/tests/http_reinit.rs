use super::http::{Mock, http_config, start_http_mock};
use super::*;
use serde_json::json;
#[tokio::test]
async fn mcp_http_reinitializes_on_404_unknown_session() {
    let (url, log, handle) = start_http_mock(Mock::Sweep).await;
    let dir = TestDir::new("http-reinit");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    let __g0 = sup.call_tool("web", "echo", json!({"msg": "hi"})).await;
    let out = __g0.expect("call after session sweep");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("ok on s2"), "{}", out.content);
    let entries = log.lock().await.clone();
    let methods: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    let want = [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
        "initialize",
        "notifications/initialized",
        "tools/call",
    ];
    assert_eq!(methods, want);
    let __a = &entries[4].1;
    assert_eq!(__a, "", "re-initialize goes without a session header");
    assert_eq!(entries[5].1, "s2");
    assert_eq!(entries[6].1, "s2", "retry uses the new session");
    handle.abort();
}
