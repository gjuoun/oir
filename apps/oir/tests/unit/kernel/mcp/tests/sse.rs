use super::super::rpc::connect_server;
use super::super::transport_sse::{SseConn, resolve_endpoint};
use super::http_mock::head_header;
use super::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex as TokioMutex, mpsc};
#[derive(Clone, Copy, PartialEq)]
enum SseMode {
    Normal,
    HangCall,
    NoEndpoint,
}
type SseLog = Arc<TokioMutex<Vec<(String, String, String)>>>;
async fn start_sse_mock(mode: SseMode) -> (String, SseLog, tokio::task::JoinHandle<()>) {
    let __c1 = tokio::net::TcpListener::bind("127.0.0.1:0").await;
    let listener = __c1.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let log: SseLog = Arc::new(TokioMutex::new(Vec::new()));
    let (tx, rx) = mpsc::unbounded_channel::<String>();
    let mut rx = Some(rx);
    let task_log = log.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let raw = read_request(&mut sock).await;
            let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
            let line = head.lines().next().unwrap_or("").to_owned();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_owned();
            let path = parts.next().unwrap_or("").to_owned();
            let accept = head_header(head, "accept");
            task_log.lock().await.push((method.clone(), path, accept));
            if method == "GET" {
                let mut resp = String::from(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\n\r\n",
                );
                if mode != SseMode::NoEndpoint {
                    resp.push_str("event: endpoint\ndata: /messages?session=abc\n\n");
                }
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.flush().await;
                let (reader, mut writer) = sock.into_split();
                if let Some(mut rx) = rx.take() {
                    tokio::spawn(async move {
                        let _reader = reader;
                        while let Some(text) = rx.recv().await {
                            if writer.write_all(text.as_bytes()).await.is_err() {
                                break;
                            }
                            let _ = writer.flush().await;
                        }
                    });
                }
                continue;
            }
            let resp = "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
            let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let rpc_method = req.get("method").and_then(Value::as_str).unwrap_or("");
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            if mode == SseMode::HangCall && rpc_method == "tools/call" {
                continue;
            }
            let result = match rpc_method {
                "initialize" => {
                    json!({"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}})
                }
                "tools/list" => {
                    let tool = json!({"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}});
                    json!({"tools": [tool]})
                }
                "tools/call" => json!({"content": [{"type": "text", "text": "sse echo: hi"}]}),
                _ => json!({}),
            };
            let payload = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
            let _ = tx.send(format!("data: {payload}\n\n"));
        }
    });
    (format!("http://{addr}/sse"), log, handle)
}
fn sse_config(name: &str, url: String) -> McpServerConfig {
    let headers = vec![("X-Test".to_owned(), "literal".to_owned())];
    let transport = McpTransport::Sse { url, headers };
    McpServerConfig {
        name: name.to_owned(),
        transport,
    }
}
#[test]
fn sse_endpoint_resolution() {
    let __t3 = "http://127.0.0.1:9/messages?session=abc";
    let __t2 = "http://127.0.0.1:9/a/b/messages";
    let __t1 = "https://example.com/sse?session=abc";
    let __t0 = "http://127.0.0.1:9/sse";
    let cases = [
        ("http://127.0.0.1:9/sse", "/messages?session=abc", __t3),
        ("http://127.0.0.1:9/a/b/sse", "messages", __t2),
        ("https://example.com/sse", "?session=abc", __t1),
        (__t0, "https://other.test/m", "https://other.test/m"),
    ];
    for (base, endpoint, want) in cases {
        assert_eq!(resolve_endpoint(base, endpoint), want, "{base} {endpoint}");
    }
}
#[tokio::test]
async fn mcp_sse_handshake_list_and_call() {
    let (url, log, handle) = start_sse_mock(SseMode::Normal).await;
    let dir = TestDir::new("sse-basic");
    let sup = Supervisor::connect(&[sse_config("legacy", url)], &dir.0).await;
    let names = catalog_names(&sup);
    assert_eq!(names, vec!["mcp__legacy__echo".to_owned()], "{names:?}");
    let __c2 = sup.call_tool("legacy", "echo", json!({}));
    let out = __c2.await.expect("call echo over SSE");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("sse echo: hi"), "{}", out.content);
    let entries = log.lock().await.clone();
    assert_eq!(entries.len(), 5, "{entries:?}");
    assert_eq!(entries[0].0, "GET");
    assert!(entries[0].1.contains("/sse"), "{entries:?}");
    let sse_accept = entries[0].2.contains("text/event-stream");
    assert!(sse_accept, "GET carries SSE accept: {:?}", entries[0].2);
    for post in &entries[1..] {
        assert_eq!(post.0, "POST");
        assert_eq!(post.1, "/messages?session=abc", "{entries:?}");
    }
    handle.abort();
}
#[tokio::test]
async fn mcp_sse_missing_endpoint_times_out() {
    let (url, _log, handle) = start_sse_mock(SseMode::NoEndpoint).await;
    let mut conn = SseConn::new(url, vec![]);
    let err = conn
        .request("initialize", json!({}), Duration::from_millis(300))
        .await
        .expect_err("missing endpoint event must time out");
    let text = err.to_string();
    assert!(text.contains("timed out"), "{text}");
    assert!(text.contains("endpoint"), "{text}");
    handle.abort();
}
#[tokio::test]
async fn mcp_sse_response_timeout() {
    let (url, _log, handle) = start_sse_mock(SseMode::HangCall).await;
    let dir = TestDir::new("sse-hang");
    let cfg = sse_config("legacy", url);
    let __c3 = connect_server(&cfg, &dir.0).await;
    let (server, tools) = __c3.expect("handshake succeeds");
    assert_eq!(tools.len(), 1);
    let mut conn = server.conn.lock().await;
    let args = json!({"name": "echo", "arguments": {}});
    let __c1 = conn.request("tools/call", args, Duration::from_millis(300));
    let err = __c1.await.expect_err("unanswered call must time out");
    let text = err.to_string();
    assert!(text.contains("timed out"), "{text}");
    drop(conn);
    drop(server);
    handle.abort();
}
