use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::serve;
use crate::client::daemon::proto::VERSION;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;

const TOKEN: &str = "test-token";

fn run_test<F: std::future::Future<Output = ()>>(future: F) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let local = tokio::task::LocalSet::new();
    rt.block_on(local.run_until(future));
}

async fn fixture(tag: &str) -> (TempTree, SocketAddr) {
    let tree = TempTree::new("oir-host-http", tag);
    let config = json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}},
    })
    .to_string();
    std::fs::write(tree.cfg().join("config.json"), config).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    shared.set_process_env(env);
    shared.host.bind(
        TOKEN.to_owned(),
        "sid-1".to_owned(),
        tree.work().to_path_buf(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let log = tree.cfg().join("daemon.log");
    tokio::task::spawn_local(async move {
        serve(listener, shared, log).await;
    });
    (tree, addr)
}

fn post(path: &str, token: Option<&str>, body: &Value) -> String {
    let body = body.to_string();
    let auth = token.map_or_default(|token| format!("Authorization: Bearer {token}\r\n"));
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

async fn send(addr: SocketAddr, raw: &str) -> Reply {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream.write_all(raw.as_bytes()).await.expect("write");
    stream.flush().await.expect("flush");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read");
    let text = String::from_utf8(buf).expect("utf8");
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("status");
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect();
    Reply {
        status,
        headers,
        body: body.to_owned(),
    }
}

fn json_body(reply: &Reply) -> Value {
    serde_json::from_str(&reply.body).expect("json body")
}

#[test]
fn http_rejects_missing_or_unknown_token() {
    run_test(async {
        let (_tree, addr) = fixture("unauthorized").await;
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        let missing = send(addr, &post("/mcp", None, &body)).await;
        assert_eq!(missing.status, 401);
        let wrong = send(addr, &post("/mcp", Some("wrong"), &body)).await;
        assert_eq!(wrong.status, 401);
    });
}

#[test]
fn http_initialize_returns_server_info() {
    run_test(async {
        let (_tree, addr) = fixture("initialize").await;
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" },
        });
        let reply = send(addr, &post("/mcp", Some(TOKEN), &body)).await;
        assert_eq!(reply.status, 200);
        assert!(
            reply
                .headers
                .iter()
                .any(|(name, value)| name == "mcp-session-id" && value == "oir-host"),
            "{:?}",
            reply.headers
        );
        let json = json_body(&reply);
        assert_eq!(json["id"], 1);
        assert_eq!(json["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(json["result"]["capabilities"]["tools"], json!({}));
        assert_eq!(json["result"]["serverInfo"]["name"], "oir");
        assert_eq!(json["result"]["serverInfo"]["version"], VERSION);
    });
}

#[test]
fn http_tools_list_returns_six_tools() {
    run_test(async {
        let (_tree, addr) = fixture("tools-list").await;
        let body = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let reply = send(addr, &post("/mcp", Some(TOKEN), &body)).await;
        assert_eq!(reply.status, 200);
        let json = json_body(&reply);
        let names: Vec<&str> = json["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(
            names,
            [
                "agent_prompt",
                "agent_steer",
                "agent_kill",
                "peer_prompt",
                "peer_steer",
                "peer_kill",
            ]
        );
    });
}

#[test]
fn http_tools_call_unknown_tool_is_error() {
    run_test(async {
        let (_tree, addr) = fixture("tools-call").await;
        let body = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "shell", "arguments": {} },
        });
        let reply = send(addr, &post("/mcp", Some(TOKEN), &body)).await;
        assert_eq!(reply.status, 200);
        let json = json_body(&reply);
        assert_eq!(json["result"]["isError"], true);
        let text = json["result"]["content"][0]["text"]
            .as_str()
            .expect("error text");
        assert!(text.contains("unknown host tool"), "{text}");
    });
}

#[test]
fn http_notification_gets_202_empty_body() {
    run_test(async {
        let (_tree, addr) = fixture("notification").await;
        let body = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let reply = send(addr, &post("/mcp", Some(TOKEN), &body)).await;
        assert_eq!(reply.status, 202);
        assert!(reply.body.is_empty(), "{}", reply.body);
    });
}

#[test]
fn http_get_is_405_with_allow() {
    run_test(async {
        let (_tree, addr) = fixture("get").await;
        let raw = "GET /mcp HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let reply = send(addr, raw).await;
        assert_eq!(reply.status, 405);
        assert!(
            reply
                .headers
                .iter()
                .any(|(name, value)| name == "allow" && value == "POST, DELETE"),
            "{:?}",
            reply.headers
        );
    });
}

#[test]
fn http_delete_is_200_and_unknown_path_is_404() {
    run_test(async {
        let (_tree, addr) = fixture("delete").await;
        let raw = "DELETE /mcp HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let reply = send(addr, raw).await;
        assert_eq!(reply.status, 200);
        assert_eq!(json_body(&reply), json!({}));
        let raw = "POST /other HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n";
        let reply = send(addr, raw).await;
        assert_eq!(reply.status, 404);
    });
}
