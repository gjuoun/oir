use super::super::rpc::connect_server;
use super::http::{Mock, http_config, start_http_mock};
use super::*;
use serde_json::json;
use std::time::Duration;
use tokio::time::Instant;
#[test]
fn mcp_connect_timeouts_are_bounded() {
    use super::super::protocol::{CONNECT_TIMEOUT, INIT_TIMEOUT, LIST_TIMEOUT};
    assert_eq!(INIT_TIMEOUT, Duration::from_secs(10));
    assert_eq!(LIST_TIMEOUT, Duration::from_secs(10));
    assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(10));
}
#[tokio::test]
async fn mcp_servers_connect_in_parallel() {
    let delay = Duration::from_millis(200);
    let (u1, _l1, h1) = start_http_mock(Mock::Slow(delay)).await;
    let (u2, _l2, h2) = start_http_mock(Mock::Slow(delay)).await;
    let (u3, _l3, h3) = start_http_mock(Mock::Slow(delay)).await;
    let dir = TestDir::new("parallel");
    let configs = [
        http_config("a", u1),
        http_config("b", u2),
        http_config("c", u3),
    ];
    let start = Instant::now();
    let sup = Supervisor::connect(&configs, &dir.0).await;
    let elapsed = start.elapsed();
    let names: Vec<&str> = sup.catalog().iter().map(|t| t.server.as_str()).collect();
    assert_eq!(names, vec!["a", "b", "c"], "catalog keeps config order");
    assert!(
        elapsed < Duration::from_millis(1200),
        "3 servers connected in {elapsed:?} (serial would be ~1.8 s)"
    );
    h1.abort();
    h2.abort();
    h3.abort();
}
#[tokio::test]
async fn failed_servers_are_isolated() {
    let session = Mock::Session {
        with_session: true,
        tools_only: false,
    };
    let (good_url, _log, good) = start_http_mock(session).await;
    let (reject_url, _log2, reject) = start_http_mock(Mock::Force(401)).await;
    let dead_url = {
        let __c1 = tokio::net::TcpListener::bind("127.0.0.1:0").await;
        let listener = __c1.expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        format!("http://{addr}/mcp")
    };
    let dir = TestDir::new("isolated");
    let configs = [
        http_config("dead", dead_url),
        http_config("reject", reject_url),
        http_config("good", good_url),
    ];
    let sup = Supervisor::connect(&configs, &dir.0).await;
    let names = catalog_names(&sup);
    assert_eq!(names, vec!["mcp__good__echo".to_owned()], "{names:?}");
    let __c2 = sup.call_tool("good", "echo", json!({}));
    let out = __c2.await.expect("call surviving server");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
    good.abort();
    reject.abort();
}
#[tokio::test]
async fn slow_server_handshake_is_capped_at_ten_seconds() {
    let (slow_url, _log, slow) = start_http_mock(Mock::Slow(Duration::from_secs(4))).await;
    let dir = TestDir::new("timeout");
    let start = Instant::now();
    let err = connect_server(&http_config("slow", slow_url), &dir.0)
        .await
        .err()
        .expect("slow handshake must fail");
    let elapsed = start.elapsed();
    assert!(err.contains("timed out after 10s connecting"), "{err}");
    let __a = elapsed >= Duration::from_secs(10) && elapsed <= Duration::from_secs(12);
    assert!(__a, "timed out after {elapsed:?}");
    slow.abort();
}
