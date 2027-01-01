pub(crate) use super::mock_http::read_request as read_http_request;
use super::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
pub(crate) type HttpLog = Arc<tokio::sync::Mutex<Vec<(String, String, String)>>>;
#[derive(Clone, Copy)]
pub(crate) enum Mock {
    Session {
        with_session: bool,
        tools_only: bool,
    },
    Force(u16),
    Sweep,
    Slow(Duration),
}
pub(crate) fn head_header(head: &str, name: &str) -> String {
    head.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            let hit = k.trim().eq_ignore_ascii_case(name);
            hit.then(|| v.trim().to_owned())
        })
        .unwrap_or_default()
}
pub(crate) fn http_config(name: &str, url: String) -> McpServerConfig {
    let headers = vec![("X-Test".to_owned(), "literal".to_owned())];
    let transport = McpTransport::Http { url, headers };
    McpServerConfig {
        name: name.to_owned(),
        transport,
    }
}
fn rpc_ok(id: &Value, result: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}
fn rpc_err(id: &Value, code: i64, message: &str) -> String {
    let body = json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}});
    body.to_string()
}
fn reply(status: &str, ctype: &str, session: Option<&str>, payload: &str) -> String {
    let mut resp = format!("HTTP/1.1 {status}\r\n");
    if !ctype.is_empty() {
        resp.push_str(&format!("content-type: {ctype}\r\n"));
    }
    if let Some(s) = session {
        resp.push_str(&format!("mcp-session-id: {s}\r\n"));
    }
    let cl = payload.len();
    resp.push_str(&format!(
        "content-length: {cl}\r\nconnection: close\r\n\r\n"
    ));
    resp.push_str(payload);
    resp
}
pub(crate) async fn start_http_mock(mode: Mock) -> (String, HttpLog, tokio::task::JoinHandle<()>) {
    use tokio::io::AsyncWriteExt as _;
    let __c1 = tokio::net::TcpListener::bind("127.0.0.1:0").await;
    let listener = __c1.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let log: HttpLog = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let log_task = log.clone();
    let handle = tokio::spawn(async move {
        let mut state = SweepState::default();
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let raw = read_http_request(&mut sock).await;
            let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
            let session = head_header(head, "mcp-session-id");
            let x_test = head_header(head, "x-test");
            let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let method = req.get("method").and_then(Value::as_str).unwrap_or("");
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            log_task
                .lock()
                .await
                .push((method.to_owned(), session.clone(), x_test));
            let resp = if let Mock::Force(code) = mode {
                let p = "unauthorized";
                let head = format!(
                    "HTTP/1.1 {code} Unauthorized\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{p}",
                    p.len()
                );
                head
            } else {
                handle_request(mode, method, &req, &id, &session, &mut state).await
            };
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/mcp"), log, handle)
}
#[derive(Default)]
struct SweepState {
    current: Option<String>,
    issued: u32,
    swept: bool,
}
async fn handle_request(
    mode: Mock,
    method: &str,
    req: &Value,
    id: &Value,
    session: &str,
    state: &mut SweepState,
) -> String {
    if let Mock::Slow(delay) = mode {
        tokio::time::sleep(delay).await;
    }
    let json_ct = "application/json";
    let sweep = matches!(mode, Mock::Sweep);
    if sweep && method != "initialize" && state.current.as_deref() != Some(session) {
        let msg = format!("unknown session {session}");
        let body = json!({"ok": false, "error": {"code": "NOT_FOUND", "message": msg}});
        return reply("404 Not Found", json_ct, None, &body.to_string());
    }
    let mut sess_header: Option<String> = None;
    let (status, ctype, payload): (&str, &str, String) = if method == "initialize" {
        let (caps, sid) = if sweep {
            state.issued += 1;
            let new_id = format!("s{}", state.issued);
            state.current = Some(new_id.clone());
            (json!({"tools": {}}), Some(new_id))
        } else {
            let with_session = matches!(
                mode,
                Mock::Session {
                    with_session: true,
                    ..
                }
            );
            let tools_only = matches!(
                mode,
                Mock::Session {
                    tools_only: true,
                    ..
                }
            );
            let caps = if tools_only {
                json!({"tools": {}})
            } else {
                json!({"tools": {}, "resources": {}, "prompts": {}})
            };
            (caps, with_session.then(|| "test-session".to_owned()))
        };
        sess_header = sid;
        let info = json!({"name": "mock", "version": "1"});
        let result =
            json!({"protocolVersion": "2025-06-18", "capabilities": caps, "serverInfo": info});
        ("200 OK", json_ct, rpc_ok(id, &result))
    } else if method == "notifications/initialized" {
        ("202 Accepted", "", String::new())
    } else if method == "tools/list" {
        let tools =
            json!([{"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}}]);
        ("200 OK", json_ct, rpc_ok(id, &json!({"tools": tools})))
    } else if method == "tools/call" && sweep {
        if state.swept {
            let text = format!("ok on {session}");
            let result = json!({"content": [{"type": "text", "text": text}]});
            ("200 OK", json_ct, rpc_ok(id, &result))
        } else {
            state.swept = true;
            state.current = None;
            let err = json!({"code": "NOT_FOUND", "message": "unknown session"});
            let body = json!({"ok": false, "error": err});
            ("404 Not Found", json_ct, body.to_string())
        }
    } else if method == "tools/call" {
        let tool = req.pointer("/params/name").and_then(Value::as_str);
        if tool == Some("rpc_err") {
            ("200 OK", json_ct, rpc_err(id, -32602, "bad tool"))
        } else {
            let msg = req.pointer("/params/arguments/msg").and_then(Value::as_str);
            let text = format!("http echo: {}", msg.unwrap_or("hi"));
            let result = json!({"content": [{"type": "text", "text": text}]});
            let ev = format!("event: message\ndata: {}\n\n", rpc_ok(id, &result));
            ("200 OK", "text/event-stream", ev)
        }
    } else if method == "resources/list" {
        let list = json!([{"uri": "echo://note", "name": "note", "mimeType": "text/plain"}]);
        ("200 OK", json_ct, rpc_ok(id, &json!({"resources": list})))
    } else if method == "resources/read" {
        let __c2 = req.pointer("/params/uri");
        let uri = __c2.and_then(Value::as_str).unwrap_or("");
        let c = json!([{"uri": uri, "mimeType": "text/plain", "text": "fixture-note"}]);
        ("200 OK", json_ct, rpc_ok(id, &json!({"contents": c})))
    } else if method == "prompts/list" {
        let args = json!([{"name": "who", "required": true}]);
        let prompts = json!([{"name": "greet", "arguments": args}]);
        ("200 OK", json_ct, rpc_ok(id, &json!({"prompts": prompts})))
    } else if method == "prompts/get" {
        let who = req.pointer("/params/arguments/who").and_then(Value::as_str);
        let text = format!("greet {}", who.unwrap_or(""));
        let content = json!({"type": "text", "text": text});
        let body =
            json!({"description": "greet", "messages": [{"role": "user", "content": content}]});
        ("200 OK", json_ct, rpc_ok(id, &body))
    } else {
        ("200 OK", json_ct, rpc_err(id, -32601, "unknown method"))
    };
    reply(status, ctype, sess_header.as_deref(), &payload)
}
