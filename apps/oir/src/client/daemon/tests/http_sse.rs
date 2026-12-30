//! SSE-specific HTTP tests: Last-Event-ID (global id) resume,
//! per-session since_seq mode, and heartbeat frames.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::tests::{Fixture, TOKEN, request};
use crate::kernel::store::AppendOptions;

fn read_sse(port: u16, extra_headers: &str, want: usize, timeout: Duration) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    s.write_all(format!("GET /api/stream HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\n{extra_headers}connection: close\r\n\r\n").as_bytes()).unwrap();
    let mut text = String::new();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let mut chunk = [0u8; 8192];
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                text.push_str(&String::from_utf8_lossy(&chunk[..n]));
                if sse_ids(&text).len() >= want && text.contains(": heartbeat") {
                    break;
                }
            }
            Err(_) => {}
        }
    }
    text
}

fn sse_ids(text: &str) -> Vec<i64> {
    text.lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter_map(|d| serde_json::from_str::<Value>(d).ok())
        .filter_map(|v| v.get("id").and_then(Value::as_i64))
        .collect()
}

#[test]
fn sse_last_event_id_resume_and_heartbeat() {
    let mut f = Fixture::new();
    let text = read_sse(f.port(), "", 3, Duration::from_secs(5));
    assert!(text.contains("text/event-stream"), "{text}");
    assert!(text.contains(": heartbeat"), "heartbeat missing: {text}");
    let ids = sse_ids(&text);
    assert_eq!(ids.len(), 3, "{text}");
    assert!(text.contains("\"type\":\"TEXT_MESSAGE_CONTENT\""), "{text}");
    // Bare since_seq on the global stream is a documented 400, even when a
    // global cursor header/param is also present (it must not be ignored).
    for (path, extra) in [
        ("/api/stream?since_seq=1", ""),
        ("/api/stream?since_seq=1", "last-event-id: 5\r\n"),
        ("/api/stream?since_seq=1&since_id=5", ""),
    ] {
        let (h, _) = request(
            f.port(),
            &format!(
                "GET {path} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\n{extra}connection: close\r\n\r\n"
            ),
        );
        assert!(h.contains("400"), "{path} / {extra}: {h}");
    }
    // Append + flush a new event, then resume from the global id cursor.
    f.store
        .append(
            &f.sid,
            "assistant",
            r#"{"content":"later"}"#,
            AppendOptions::default(),
        )
        .unwrap();
    f.store.flush().unwrap();
    let last = *ids.last().unwrap();
    let text2 = read_sse(
        f.port(),
        &format!("last-event-id: {last}\r\n"),
        1,
        Duration::from_secs(5),
    );
    let ids2 = sse_ids(&text2);
    assert_eq!(ids2.len(), 1, "{text2}");
    assert!(ids2[0] > last, "{text2}");
}

#[test]
fn sse_per_session_since_seq_mode() {
    let f = Fixture::new();
    let mut s = TcpStream::connect(("127.0.0.1", f.port())).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    s.write_all(format!("GET /api/stream?session_id={}&since_seq=2 HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\nconnection: close\r\n\r\n", f.sid).as_bytes()).unwrap();
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && sse_ids(&text).is_empty() {
        let mut chunk = [0u8; 8192];
        if let Ok(n) = s.read(&mut chunk) {
            text.push_str(&String::from_utf8_lossy(&chunk[..n]));
        }
    }
    let ids = sse_ids(&text);
    assert_eq!(ids.len(), 1, "{text}");
    assert!(text.contains("\"seq\":3"), "{text}");
}
