use std::time::Duration;

use super::super::rpc::connect_server;
use super::http::{http_config, start_http_mcp_mock};
use super::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt as _};
use tokio::time::Instant;

async fn read_request(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let Ok(n) = sock.read(&mut chunk).await else {
            return String::new();
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if buf.len() >= pos + 4 + len {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// MCP mock that answers the connect handshake after `delay` per reply.
async fn spawn_mock(delay: Duration) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock");
    let addr = listener.local_addr().expect("mock addr");
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let raw = read_request(&mut sock).await;
                tokio::time::sleep(delay).await;
                let (_, body) = raw.split_once("\r\n\r\n").unwrap_or(("", ""));
                let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let method = req.get("method").and_then(Value::as_str).unwrap_or("");
                let (status, payload) = match method {
                    "initialize" => (
                        "200 OK",
                        json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}).to_string(),
                    ),
                    "tools/list" => (
                        "200 OK",
                        json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}}).to_string(),
                    ),
                    _ => ("202 Accepted", String::new()),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/mcp"), handle)
}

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
    let (u1, h1) = spawn_mock(delay).await;
    let (u2, h2) = spawn_mock(delay).await;
    let (u3, h3) = spawn_mock(delay).await;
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
    // Serial would be 3 servers x 3 requests x 200 ms = 1.8 s; parallel is ~0.6 s.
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
    let (good_url, _log, good) = start_http_mcp_mock(true, None, false).await;
    let (reject_url, _log2, reject) = start_http_mcp_mock(true, Some(401), false).await;
    let dead_url = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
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
    let names: Vec<String> = sup
        .catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect();
    assert_eq!(names, vec!["mcp__good__echo".to_owned()], "{names:?}");
    let out = sup
        .call_tool("good", "echo", json!({}))
        .await
        .expect("call surviving server");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
    good.abort();
    reject.abort();
}

#[tokio::test]
async fn slow_server_handshake_is_capped_at_ten_seconds() {
    // 4 s per reply: every step is under the 10 s step timeout, but the
    // 3-request handshake would take 12 s without the overall connect cap.
    let (slow_url, slow) = spawn_mock(Duration::from_secs(4)).await;
    let dir = TestDir::new("timeout");
    let start = Instant::now();
    let err = connect_server(&http_config("slow", slow_url), &dir.0)
        .await
        .err()
        .expect("slow handshake must fail");
    let elapsed = start.elapsed();
    assert!(err.contains("timed out after 10s connecting"), "{err}");
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed <= Duration::from_secs(12),
        "timed out after {elapsed:?}"
    );
    slow.abort();
}
