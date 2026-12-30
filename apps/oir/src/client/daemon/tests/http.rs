//! HTTP API unit tests over raw TCP (no reqwest in dev-deps): auth,
//! route JSON shapes, since_seq pagination, SSE Last-Event-ID resume +
//! heartbeat, CORS, and loopback-only binding.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::super::http::HttpState;
use super::super::http_server::{HttpHandle, spawn_http};
use crate::kernel::store::{AppendOptions, SessionOptions, Store};

pub(super) const TOKEN: &str = "test-token";

pub(super) struct Fixture {
    pub(super) store: Store,
    pub(super) sid: String,
    handle: Option<HttpHandle>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session("/tmp/http", SessionOptions::default())
            .unwrap();
        for (kind, payload) in [
            ("user", r#"{"content":"hello"}"#),
            ("assistant", r#"{"content":"world"}"#),
            ("tool_result", r#"{"tool_call_id":"t1","content":"done"}"#),
        ] {
            store
                .append(&sid, kind, payload, AppendOptions::default())
                .unwrap();
        }
        store.flush().unwrap();
        let heartbeat = Duration::from_millis(80);
        let handle = spawn_http(
            HttpState::from_store(store.clone(), TOKEN).with_heartbeat(heartbeat),
            None,
        )
        .unwrap();
        Self {
            store,
            sid,
            handle: Some(handle),
        }
    }
    pub(super) fn port(&self) -> u16 {
        self.handle.as_ref().expect("handle").port()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            h.stop();
        }
    }
}

pub(super) fn request(port: u16, raw: &str) -> (String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut chunk = [0u8; 8192];
    loop {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).into_owned();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let len = text[..pos]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0).to_owned())
                        })
                        .unwrap_or(0);
                    if text.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
        }
        if Instant::now() > deadline {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    match text.find("\r\n\r\n") {
        Some(pos) => (text[..pos].to_owned(), text[pos + 4..].to_owned()),
        None => (text, String::new()),
    }
}

pub(super) fn get(port: u16, path: &str, auth: bool) -> (String, String) {
    let auth_line = if auth {
        format!("authorization: Bearer {TOKEN}\r\n")
    } else {
        String::new()
    };
    request(
        port,
        &format!("GET {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{auth_line}connection: close\r\n\r\n"),
    )
}

pub(super) fn body_json(body: &str) -> Value {
    serde_json::from_str(body).unwrap()
}

#[test]
fn unauthorized_without_or_wrong_token_is_401() {
    let f = Fixture::new();
    let (h, _) = get(f.port(), "/api/sessions", false);
    assert!(h.contains("401"), "{h}");
    let (h2, _) = request(
        f.port(),
        "GET /api/sessions HTTP/1.1\r\nhost: x\r\nauthorization: Bearer wrong\r\nconnection: close\r\n\r\n",
    );
    assert!(h2.contains("401"), "{h2}");
    let (h3, _) = get(f.port(), "/api/sessions", true);
    assert!(h3.contains("200"), "{h3}");
}

#[test]
fn sessions_list_and_summary_shapes_and_404() {
    let f = Fixture::new();
    let (_, body) = get(f.port(), "/api/sessions", true);
    let v = body_json(&body);
    assert_eq!(v["sessions"][0]["id"], f.sid);
    assert_eq!(v["count"], 1);
    let (_, body) = get(f.port(), &format!("/api/sessions/{}", f.sid), true);
    let v = body_json(&body);
    assert_eq!(v["id"], f.sid);
    assert_eq!(v["n_events"], 3);
    assert!(v["created_ns"].as_i64().unwrap() > 0);
    let (h, _) = get(f.port(), "/api/sessions/nope123", true);
    assert!(h.contains("404"), "{h}");
}

#[test]
fn events_since_seq_pagination() {
    let f = Fixture::new();
    let (_, b1) = get(
        f.port(),
        &format!("/api/sessions/{}/events?since_seq=0&limit=2", f.sid),
        true,
    );
    let v1 = body_json(&b1);
    assert_eq!(v1["events"].as_array().unwrap().len(), 2);
    assert_eq!(v1["has_more"], true);
    assert_eq!(v1["next_since_seq"], 2);
    let (_, b2) = get(
        f.port(),
        &format!("/api/sessions/{}/events?since_seq=2&limit=2", f.sid),
        true,
    );
    let v2 = body_json(&b2);
    assert_eq!(v2["events"].as_array().unwrap().len(), 1);
    assert_eq!(v2["has_more"], false);
    assert_eq!(v2["events"][0]["seq"], 3);
    assert_eq!(v2["events"][0]["kind"], "tool_result");
    let (h, _) = get(f.port(), "/api/sessions/nope123/events", true);
    assert!(h.contains("404"), "{h}");
}

#[test]
fn jobs_route_shape() {
    let mut f = Fixture::new();
    let spawn = f
        .store
        .append(
            &f.sid,
            "agent_spawn",
            "{}",
            AppendOptions {
                job_status: Some("running".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let kid = f
        .store
        .create_session(
            "/tmp/http",
            SessionOptions {
                parent_session: f.sid.clone(),
                spawn_event: Some(spawn.id),
                agent: "worker".into(),
                ..Default::default()
            },
        )
        .unwrap();
    f.store
        .append(&kid, "user", "{}", AppendOptions::default())
        .unwrap();
    f.store.flush().unwrap();
    let (_, body) = get(f.port(), &format!("/api/sessions/{}/jobs", f.sid), true);
    let v = body_json(&body);
    assert_eq!(v["root_session"], f.sid);
    assert_eq!(v["jobs"][0]["kind"], "agent_spawn");
    assert_eq!(v["tree"][0]["session"]["id"], kid);
    assert_eq!(v["tree"][0]["job"]["session_id"], kid);
}

#[test]
fn cors_preflight_and_loopback_origin_only() {
    let f = Fixture::new();
    let preflight = |origin: Option<&str>| {
        let origin_line = origin.map_or_else(String::new, |o| format!("origin: {o}\r\n"));
        request(
            f.port(),
            &format!(
                "OPTIONS /api/sessions HTTP/1.1\r\nhost: x\r\n{origin_line}access-control-request-method: GET\r\n\r\n"
            ),
        )
        .0
    };
    let loopback = preflight(Some("http://localhost:5173"));
    assert!(loopback.contains("204"), "{loopback}");
    assert!(
        loopback
            .to_ascii_lowercase()
            .contains("access-control-allow-origin: http://localhost:5173"),
        "{loopback}"
    );
    // No Origin and non-loopback Origin preflights must not get ACAO (never `*`).
    let none = preflight(None);
    assert!(
        !none
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"),
        "{none}"
    );
    assert!(!none.contains('*'), "{none}");
    let evil = preflight(Some("https://evil.example"));
    assert!(
        !evil
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"),
        "{evil}"
    );
    assert!(!evil.contains('*'), "{evil}");
    let (h2, _) = request(
        f.port(),
        &format!(
            "GET /api/sessions HTTP/1.1\r\nhost: x\r\norigin: http://localhost:5173\r\nauthorization: Bearer {TOKEN}\r\nconnection: close\r\n\r\n"
        ),
    );
    assert!(
        h2.to_ascii_lowercase()
            .contains("access-control-allow-origin: http://localhost:5173"),
        "{h2}"
    );
    let (h3, _) = request(
        f.port(),
        &format!(
            "GET /api/sessions HTTP/1.1\r\nhost: x\r\norigin: https://evil.example\r\nauthorization: Bearer {TOKEN}\r\nconnection: close\r\n\r\n"
        ),
    );
    assert!(
        !h3.to_ascii_lowercase()
            .contains("access-control-allow-origin"),
        "{h3}"
    );
}

#[test]
fn binds_only_loopback_with_os_port() {
    let f = Fixture::new();
    let h = f.handle.as_ref().expect("handle");
    assert_eq!(h.addr().ip(), std::net::IpAddr::from([127, 0, 0, 1]));
    assert!(h.port() > 0);
    assert_eq!(h.token(), TOKEN);
}

#[test]
fn http_plane_survives_past_graceful_timeout_window() {
    // Regression: the serve future must not be time-boxed by
    // GRACEFUL_TIMEOUT (2s) from startup; only post-shutdown drain is.
    let f = Fixture::new();
    std::thread::sleep(Duration::from_millis(2500));
    let (h, _) = get(f.port(), "/api/sessions", true);
    assert!(h.contains("200"), "{h}");
}
