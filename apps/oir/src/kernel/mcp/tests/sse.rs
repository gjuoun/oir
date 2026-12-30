//! Legacy HTTP+SSE transport tests against a local TCP mock server.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex as TokioMutex, mpsc};

use super::super::rpc::connect_server;
use super::super::transport_sse::{SseConn, resolve_endpoint};
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum SseMode {
    Normal,
    HangCall,
    NoEndpoint,
}

type SseLog = Arc<TokioMutex<Vec<(String, String, String)>>>;

async fn read_request(sock: &mut TcpStream) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = match sock.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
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

fn header(head: &str, name: &str) -> String {
    head.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_owned())
        })
        .unwrap_or_default()
}

/// Mock legacy SSE server: GET holds the event stream open (sending the
/// endpoint event unless NoEndpoint), POSTs answer 202 and the JSON-RPC
/// reply is pushed onto the stream.
async fn start_sse_mock(mode: SseMode) -> (String, SseLog, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind sse mock");
    let addr = listener.local_addr().expect("addr");
    let log: SseLog = Arc::new(TokioMutex::new(Vec::new()));
    let (events_tx, events_rx) = mpsc::unbounded_channel::<String>();
    // Taken by the first GET's writer task; later GETs just park.
    let mut events_rx = Some(events_rx);
    let task_log = log.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let raw = read_request(&mut sock).await;
            let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
            let request_line = head.lines().next().unwrap_or("").to_owned();
            let method = request_line
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_owned();
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .to_owned();
            let accept = header(head, "accept");
            task_log
                .lock()
                .await
                .push((method.clone(), path.clone(), accept));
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
                if let Some(mut rx) = events_rx.take() {
                    // The writer task owns both halves (the read half is
                    // held only to keep the socket open); the accept loop
                    // continues so POSTs are accepted and their replies
                    // pushed onto this stream via the events channel.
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
            // POST: accept, then deliver the reply over the SSE stream.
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
                    json!({"tools": [{"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}}]})
                }
                "tools/call" => json!({"content": [{"type": "text", "text": "sse echo: hi"}]}),
                _ => json!({}),
            };
            let payload = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
            let _ = events_tx.send(format!("data: {payload}\n\n"));
        }
    });
    (format!("http://{addr}/sse"), log, handle)
}

fn sse_config(name: &str, url: String) -> McpServerConfig {
    McpServerConfig {
        name: name.to_owned(),
        transport: McpTransport::Sse {
            url,
            headers: vec![("X-Test".to_owned(), "literal".to_owned())],
        },
    }
}

#[test]
fn sse_endpoint_resolution() {
    assert_eq!(
        resolve_endpoint("http://127.0.0.1:9/sse", "/messages?session=abc"),
        "http://127.0.0.1:9/messages?session=abc"
    );
    assert_eq!(
        resolve_endpoint("http://127.0.0.1:9/a/b/sse", "messages"),
        "http://127.0.0.1:9/a/b/messages"
    );
    assert_eq!(
        resolve_endpoint("https://example.com/sse", "?session=abc"),
        "https://example.com/sse?session=abc"
    );
    assert_eq!(
        resolve_endpoint("http://127.0.0.1:9/sse", "https://other.test/m"),
        "https://other.test/m"
    );
}

#[tokio::test]
async fn mcp_sse_handshake_list_and_call() {
    let (url, log, handle) = start_sse_mock(SseMode::Normal).await;
    let dir = TestDir::new("sse-basic");
    let sup = Supervisor::connect(&[sse_config("legacy", url)], &dir.0).await;
    let names: Vec<String> = sup
        .catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect();
    assert_eq!(names, vec!["mcp__legacy__echo".to_owned()], "{names:?}");
    let out = sup
        .call_tool("legacy", "echo", json!({}))
        .await
        .expect("call echo over SSE");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("sse echo: hi"), "{}", out.content);

    let entries = log.lock().await.clone();
    // GET stream + POSTs: initialize, notifications/initialized, tools/list, tools/call.
    assert_eq!(entries.len(), 5, "{entries:?}");
    assert_eq!(entries[0].0, "GET");
    assert!(entries[0].1.contains("/sse"), "{entries:?}");
    assert!(
        entries[0].2.contains("text/event-stream"),
        "GET carries SSE accept: {:?}",
        entries[0].2
    );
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
    let (server, tools) = connect_server(&sse_config("legacy", url), &dir.0)
        .await
        .expect("handshake succeeds");
    assert_eq!(tools.len(), 1);
    let mut conn = server.conn.lock().await;
    let err = conn
        .request(
            "tools/call",
            json!({"name": "echo", "arguments": {}}),
            Duration::from_millis(300),
        )
        .await
        .expect_err("unanswered call must time out");
    let text = err.to_string();
    assert!(text.contains("timed out"), "{text}");
    drop(conn);
    drop(server);
    handle.abort();
}
