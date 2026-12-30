use std::sync::Arc;

use super::super::rpc::connect_server;
use super::*;
use serde_json::{Value, json};

pub(crate) async fn read_http_request(stream: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await.expect("read request");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
        let content_length: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if buf.len() >= pos + 4 + content_length {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

type HttpLog = Arc<tokio::sync::Mutex<Vec<(String, String, String)>>>;

pub(crate) async fn start_http_mcp_mock(
    with_session: bool,
    force_status: Option<u16>,
    tools_only: bool,
) -> (String, HttpLog, tokio::task::JoinHandle<()>) {
    use tokio::io::AsyncWriteExt as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let log: HttpLog = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let log_task = log.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let raw = read_http_request(&mut sock).await;
            let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
            let header = |name: &str| -> String {
                head.lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case(name)
                            .then(|| v.trim().to_owned())
                    })
                    .unwrap_or_default()
            };
            let session = header("mcp-session-id");
            let x_test = header("x-test");
            let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let method = req
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            log_task
                .lock()
                .await
                .push((method.clone(), session, x_test));

            if let Some(code) = force_status {
                let payload = "unauthorized";
                let resp = format!(
                    "HTTP/1.1 {code} Unauthorized\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                continue;
            }

            let (status, ctype, session_header, payload): (&str, &str, Option<&str>, String) =
            match method.as_str() {
                "initialize" => {
                    let caps = if tools_only {
                        json!({"tools": {}})
                    } else {
                        json!({"tools": {}, "resources": {}, "prompts": {}})
                    };
                    (
                        "200 OK",
                        "application/json",
                        with_session.then_some("test-session"),
                        json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-06-18","capabilities":caps,"serverInfo":{"name":"mock","version":"1"}}}).to_string(),
                    )
                }
                "notifications/initialized" => {
                    ("202 Accepted", "", None, String::new())
                }
                "tools/list" => (
                    "200 OK",
                    "application/json",
                    None,
                    json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"echo","description":"Echo","inputSchema":{"type":"object"}}]}}).to_string(),
                ),
                "tools/call" => {
                    let tool = req
                        .pointer("/params/name")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if tool == "rpc_err" {
                        (
                            "200 OK",
                            "application/json",
                            None,
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"bad tool"}}).to_string(),
                        )
                    } else {
                        // Echo the caller's msg back (default "hi") so tests
                        // can request an arbitrarily large result.
                        let msg = req
                            .pointer("/params/arguments/msg")
                            .and_then(Value::as_str)
                            .unwrap_or("hi");
                        let inner = json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":format!("http echo: {msg}")}]}});
                        (
                            "200 OK",
                            "text/event-stream",
                            None,
                            format!("event: message\ndata: {inner}\n\n"),
                        )
                    }
                }
                "resources/list" => (
                    "200 OK",
                    "application/json",
                    None,
                    json!({"jsonrpc":"2.0","id":id,"result":{"resources":[{"uri":"echo://note","name":"note","mimeType":"text/plain"}]}}).to_string(),
                ),
                "resources/read" => {
                    let uri = req
                        .pointer("/params/uri")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    (
                        "200 OK",
                        "application/json",
                        None,
                        json!({"jsonrpc":"2.0","id":id,"result":{"contents":[{"uri":uri,"mimeType":"text/plain","text":"fixture-note"}]}}).to_string(),
                    )
                }
                "prompts/list" => (
                    "200 OK",
                    "application/json",
                    None,
                    json!({"jsonrpc":"2.0","id":id,"result":{"prompts":[{"name":"greet","arguments":[{"name":"who","required":true}]}]}}).to_string(),
                ),
                "prompts/get" => {
                    let who = req
                        .pointer("/params/arguments/who")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    (
                        "200 OK",
                        "application/json",
                        None,
                        json!({"jsonrpc":"2.0","id":id,"result":{"description":"greet","messages":[{"role":"user","content":{"type":"text","text":format!("greet {who}")}}]}}).to_string(),
                    )
                }
                _ => (
                    "200 OK",
                    "application/json",
                    None,
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unknown method"}}).to_string(),
                ),
            };
            let mut resp = format!("HTTP/1.1 {status}\r\n");
            if !ctype.is_empty() {
                resp.push_str(&format!("content-type: {ctype}\r\n"));
            }
            if let Some(session) = session_header {
                resp.push_str(&format!("mcp-session-id: {session}\r\n"));
            }
            resp.push_str(&format!(
                "content-length: {}\r\nconnection: close\r\n\r\n{payload}",
                payload.len()
            ));
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/mcp"), log, handle)
}

pub(crate) fn http_config(name: &str, url: String) -> McpServerConfig {
    McpServerConfig {
        name: name.to_owned(),
        transport: McpTransport::Http {
            url,
            headers: vec![("X-Test".to_owned(), "literal".to_owned())],
        },
    }
}

#[tokio::test]
async fn mcp_http_session_and_sse_call() {
    let (url, log, handle) = start_http_mcp_mock(true, None, false).await;
    let dir = TestDir::new("http-session");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    let names: Vec<String> = sup
        .catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect();
    assert_eq!(names, vec!["mcp__web__echo".to_owned()]);
    let out = sup
        .call_tool("web", "echo", json!({"msg": "hi"}))
        .await
        .expect("call echo");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);

    let entries = log.lock().await.clone();
    let methods: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(
        methods,
        vec![
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
    assert_eq!(entries[0].1, "", "initialize goes without a session header");
    assert_eq!(entries[1].1, "test-session");
    assert_eq!(entries[2].1, "test-session", "tools/list echoes session id");
    assert_eq!(entries[3].1, "test-session");
    assert!(
        entries.iter().all(|e| e.2 == "literal"),
        "configured header sent: {entries:?}"
    );
    handle.abort();
}

#[tokio::test]
async fn mcp_http_without_session_header() {
    let (url, log, handle) = start_http_mcp_mock(false, None, false).await;
    let dir = TestDir::new("http-no-session");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    assert_eq!(sup.catalog().len(), 1, "{:?}", sup.catalog());
    let out = sup
        .call_tool("web", "echo", json!({}))
        .await
        .expect("call without session");
    assert!(out.content.contains("http echo: hi"), "{}", out.content);
    let entries = log.lock().await.clone();
    assert!(entries.iter().all(|e| e.1.is_empty()), "{entries:?}");
    handle.abort();
}

#[tokio::test]
async fn mcp_http_errors() {
    let (url, _log, handle) = start_http_mcp_mock(true, None, false).await;
    let dir = TestDir::new("http-errors");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    let out = sup
        .call_tool("web", "rpc_err", json!({}))
        .await
        .expect("RPC error is a tool error");
    assert!(out.is_error);
    assert!(
        out.content.contains("-32602") && out.content.contains("bad tool"),
        "{}",
        out.content
    );
    handle.abort();

    let (url401, _log2, handle2) = start_http_mcp_mock(true, Some(401), false).await;
    let err = connect_server(&http_config("web", url401), &dir.0)
        .await
        .err()
        .expect("401 must fail connect");
    assert!(err.contains("401") && err.contains("credentials"), "{err}");
    handle2.abort();
}
