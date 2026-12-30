use std::sync::Arc;

use super::http::{http_config, read_http_request};
use super::*;
use serde_json::{Value, json};

type SweepLog = Arc<tokio::sync::Mutex<Vec<(String, String)>>>;

/// HTTP MCP mock whose session is swept: the first tools/call answers 404
/// (unknown session), a new initialize issues a new id, later calls succeed.
async fn start_sweeping_mock() -> (String, SweepLog, tokio::task::JoinHandle<()>) {
    use tokio::io::AsyncWriteExt as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let log: SweepLog = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let log_task = log.clone();
    let handle = tokio::spawn(async move {
        let mut current: Option<String> = None;
        let mut issued = 0u32;
        let mut swept = false;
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
                .push((method.clone(), session.clone()));

            let (status, ctype, sess_header, payload): (&str, &str, Option<String>, String) =
                if method == "initialize" {
                    issued += 1;
                    let new_id = format!("s{issued}");
                    current = Some(new_id.clone());
                    (
                        "200 OK",
                        "application/json",
                        Some(new_id),
                        json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"mock","version":"1"}}}).to_string(),
                    )
                } else if current.as_deref() != Some(session.as_str()) {
                    (
                        "404 Not Found",
                        "application/json",
                        None,
                        json!({"ok":false,"error":{"code":"NOT_FOUND","message":format!("unknown session {session}")}}).to_string(),
                    )
                } else if method == "notifications/initialized" {
                    ("202 Accepted", "", None, String::new())
                } else if method == "tools/list" {
                    (
                        "200 OK",
                        "application/json",
                        None,
                        json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"echo","description":"Echo","inputSchema":{"type":"object"}}]}}).to_string(),
                    )
                } else if method == "tools/call" && !swept {
                    swept = true;
                    current = None;
                    (
                        "404 Not Found",
                        "application/json",
                        None,
                        json!({"ok":false,"error":{"code":"NOT_FOUND","message":"unknown session"}}).to_string(),
                    )
                } else if method == "tools/call" {
                    (
                        "200 OK",
                        "application/json",
                        None,
                        json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":format!("ok on {session}")}]}}).to_string(),
                    )
                } else {
                    (
                        "200 OK",
                        "application/json",
                        None,
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unknown method"}}).to_string(),
                    )
                };
            let mut resp = format!("HTTP/1.1 {status}\r\n");
            if !ctype.is_empty() {
                resp.push_str(&format!("content-type: {ctype}\r\n"));
            }
            if let Some(session) = sess_header {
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

#[tokio::test]
async fn mcp_http_reinitializes_on_404_unknown_session() {
    let (url, log, handle) = start_sweeping_mock().await;
    let dir = TestDir::new("http-reinit");
    let sup = Supervisor::connect(&[http_config("web", url)], &dir.0).await;
    let out = sup
        .call_tool("web", "echo", json!({"msg": "hi"}))
        .await
        .expect("call after session sweep");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("ok on s2"), "{}", out.content);

    let entries = log.lock().await.clone();
    let methods: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(
        methods,
        vec![
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "initialize",
            "notifications/initialized",
            "tools/call"
        ]
    );
    assert_eq!(
        entries[4].1, "",
        "re-initialize goes without a session header"
    );
    assert_eq!(entries[5].1, "s2");
    assert_eq!(entries[6].1, "s2", "retry uses the new session");
    handle.abort();
}
