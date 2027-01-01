#![allow(dead_code)]
//! Shared mock-HTTP request reading/response framing for unit tests
//! (turn, llm, mcp, transport): read one Content-Length framed
//! request from a TCP stream and frame a bare HTTP/1.1 response.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A request-recording mock server: base URL, captured request bodies and
/// the accept-loop task handle.
pub(crate) type Bodies = Arc<Mutex<Vec<String>>>;

pub(crate) async fn read_request_bytes(stream: &mut tokio::net::TcpStream) -> Vec<u8> {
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
        let __g0 = head.lines().find_map(|l| l.strip_prefix("content-length:"));
        let content_length: usize = __g0.and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        if buf.len() >= pos + 4 + content_length {
            break;
        }
    }
    buf
}

pub(crate) async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    String::from_utf8_lossy(&read_request_bytes(stream).await).into_owned()
}

pub(crate) fn http_response(status: &str, extra: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Binds an ephemeral loopback listener synchronously and returns its
/// `/v1` base URL with the tokio listener.
pub(crate) fn bind() -> (String, tokio::net::TcpListener) {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind std");
    let addr = std_listener.local_addr().expect("addr");
    std_listener.set_nonblocking(true).expect("nonblocking");
    let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
    (format!("http://{addr}/v1"), listener)
}

/// Sequential mock server: records every request body and answers the
/// n-th (1-based) accepted connection with `handler(n)`.
pub(crate) fn start<F>(handler: F) -> (String, Bodies, tokio::task::JoinHandle<()>)
where
    F: Fn(usize) -> Vec<u8> + Send + Sync + 'static,
{
    let bodies: Bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let handler = Arc::new(handler);
    let (base, listener) = bind();
    let task = tokio::spawn(async move {
        let mut n = 0usize;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            n += 1;
            let body = read_request(&mut sock).await;
            seen.lock().expect("bodies lock").push(body);
            let response = handler(n);
            let _ = sock.write_all(&response).await;
            let _ = sock.flush().await;
        }
    });
    (base, bodies, task)
}
