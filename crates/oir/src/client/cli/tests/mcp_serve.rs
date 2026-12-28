use std::path::PathBuf;

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

use super::Shim;
use crate::client::daemon::proto::{self, ErrorKind, Line, Request};

fn temp_socket(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("oir-mcp-serve-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir.join("daemon.sock")
}

fn fake_daemon(socket: &std::path::Path, reply: Line) -> tokio::task::JoinHandle<Request> {
    let listener = UnixListener::bind(socket).expect("bind");
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let (read, mut write) = stream.into_split();
        let mut reader = BufReader::new(read);
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("read");
        let request = proto::decode_request(line.trim_end()).expect("decode");
        let encoded = proto::encode_line(&reply).expect("encode");
        write.write_all(encoded.as_bytes()).await.expect("write");
        write.write_all(b"\n").await.expect("newline");
        write.flush().await.expect("flush");
        request
    })
}

fn shim(socket: PathBuf) -> Shim {
    Shim {
        socket,
        token: "tok".to_owned(),
        session_id: "sid-1".to_owned(),
    }
}

#[tokio::test]
async fn tools_list_forwards_to_daemon() {
    let socket = temp_socket("list");
    let reply = Line::HostTools {
        tools: vec![json!({ "name": "peer_prompt" })],
    };
    let handle = fake_daemon(&socket, reply);
    let out = shim(socket)
        .handle(&json!({ "id": 3, "method": "tools/list" }))
        .await;
    assert_eq!(out["result"]["tools"][0]["name"], "peer_prompt");
    assert_eq!(
        handle.await.expect("daemon task"),
        Request::HostTools {
            token: "tok".to_owned()
        }
    );
}

#[tokio::test]
async fn tools_call_wraps_ack_text() {
    let socket = temp_socket("call");
    let reply = Line::HostToolAck {
        session_id: "sid-1".to_owned(),
        tool: "peer_prompt".to_owned(),
        body: "{\"job_id\":\"j1\"}".to_owned(),
    };
    let handle = fake_daemon(&socket, reply);
    let out = shim(socket)
        .call_tool(&json!({ "name": "peer_prompt", "arguments": { "task": "t" } }))
        .await;
    assert_eq!(out["result"]["isError"], false);
    assert_eq!(out["result"]["content"][0]["text"], "{\"job_id\":\"j1\"}");
    assert_eq!(
        handle.await.expect("daemon task"),
        Request::HostToolCall {
            token: "tok".to_owned(),
            session_id: "sid-1".to_owned(),
            tool: "peer_prompt".to_owned(),
            input: json!({ "task": "t" }),
        }
    );
}

#[tokio::test]
async fn tools_call_error_is_marked_is_error() {
    let socket = temp_socket("err");
    let reply = Line::Error {
        kind: ErrorKind::Runtime,
        message: "unknown peer".to_owned(),
    };
    let handle = fake_daemon(&socket, reply);
    let out = shim(socket)
        .call_tool(&json!({ "name": "peer_prompt", "arguments": {} }))
        .await;
    assert_eq!(out["result"]["isError"], true);
    assert_eq!(out["result"]["content"][0]["text"], "unknown peer");
    let _ = handle.await;
}

#[tokio::test]
async fn tools_call_without_daemon_is_marked_is_error() {
    let socket = temp_socket("gone");
    let out = shim(socket)
        .call_tool(&json!({ "name": "peer_kill", "arguments": {} }))
        .await;
    assert_eq!(out["result"]["isError"], true);
}

#[tokio::test]
async fn initialize_and_unknown_methods_answer() {
    let socket = temp_socket("init");
    let out = shim(socket)
        .handle(&json!({ "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } }))
        .await;
    assert_eq!(out["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(out["result"]["serverInfo"]["name"], "oir");
    let socket = temp_socket("discover");
    let out = shim(socket)
        .handle(&json!({ "id": 2, "method": "server/discover" }))
        .await;
    assert_eq!(out["result"], json!({}));
    let out = shim(temp_socket("ping"))
        .handle(&json!({ "id": 4, "method": "ping" }))
        .await;
    assert_eq!(out["result"], json!({}));
    let out = shim(temp_socket("unknown"))
        .handle(&json!({ "id": 5, "method": "resources/list" }))
        .await;
    assert_eq!(out["result"], json!({}));
}
