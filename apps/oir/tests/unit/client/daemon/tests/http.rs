//! HTTP API unit tests over raw TCP (no reqwest in dev-deps): auth,
//! route JSON shapes, since_seq pagination, SSE Last-Event-ID resume +
//! heartbeat, CORS, and loopback-only binding.
use super::super::http::HttpState;
use super::super::http_server::{HttpHandle, spawn_http};
use crate::kernel::store::{AppendOptions, SessionOptions, Store};
use serde_json::Value;
use std::time::Duration;
pub(super) const TOKEN: &str = "test-token";
pub(super) struct Fixture {
    pub(super) store: Store,
    pub(super) sid: String,
    handle: Option<HttpHandle>,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let mut store = Store::open(":memory:").unwrap();
        let __c1 = store.create_session("/tmp/http", SessionOptions::default());
        let sid = __c1.unwrap();
        for (kind, payload) in [
            ("user", r#"{"content":"hello"}"#),
            ("assistant", r#"{"content":"world"}"#),
            ("tool_result", r#"{"tool_call_id":"t1","content":"done"}"#),
        ] {
            let __c2 = store.append(&sid, kind, payload, AppendOptions::default());
            __c2.unwrap();
        }
        store.flush().unwrap();
        let heartbeat = Duration::from_millis(80);
        let __a0 = HttpState::from_store(store.clone(), TOKEN).with_heartbeat(heartbeat);
        let handle = spawn_http(__a0, None).unwrap();
        Self {
            store,
            sid,
            handle: Some(handle),
        }
    }
    pub(super) fn port(&self) -> u16 {
        self.handle.as_ref().expect("handle").port()
    }
    pub(super) fn take_handle(&mut self) -> Option<HttpHandle> {
        self.handle.take()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            h.stop();
        }
    }
}
#[path = "../../../../e2e_support/http_raw.rs"]
mod http_raw;
use http_raw::http_raw;

pub(super) fn request(port: u16, raw: &str) -> (String, String) {
    http_raw(port, raw, Duration::from_secs(3))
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
pub(super) fn header(h: &str, name: &str) -> Option<String> {
    let prefix = format!("{}:", name.to_ascii_lowercase());
    h.lines().find_map(|line| {
        line.to_ascii_lowercase()
            .strip_prefix(&prefix)
            .map(|v| v.trim().to_owned())
    })
}
pub(super) fn get_json(port: u16, path: &str) -> Value {
    body_json(&get(port, path, true).1)
}
#[test]
fn unauthorized_and_sessions_list_shapes() {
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
    // sessions_list_and_summary_shapes_and_404
    let v = get_json(f.port(), "/api/sessions");
    assert_eq!(v["sessions"][0]["id"], f.sid);
    assert_eq!(v["count"], 1);
    let v = get_json(f.port(), &format!("/api/sessions/{}", f.sid));
    assert_eq!(v["id"], f.sid);
    assert_eq!(v["n_events"], 3);
    assert!(v["created_ns"].as_i64().unwrap() > 0);
    let (h, _) = get(f.port(), "/api/sessions/nope123", true);
    assert!(h.contains("404"), "{h}");
}
#[test]
fn events_since_seq_pagination() {
    let f = Fixture::new();
    let v1 = get_json(
        f.port(),
        &format!("/api/sessions/{}/events?since_seq=0&limit=2", f.sid),
    );
    assert_eq!(v1["events"].as_array().unwrap().len(), 2);
    assert_eq!(v1["has_more"], true);
    assert_eq!(v1["next_since_seq"], 2);
    let v2 = get_json(
        f.port(),
        &format!("/api/sessions/{}/events?since_seq=2&limit=2", f.sid),
    );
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
    let __c3 = f.store.append(&kid, "user", "{}", AppendOptions::default());
    __c3.unwrap();
    f.store.flush().unwrap();
    let v = get_json(f.port(), &format!("/api/sessions/{}/jobs", f.sid));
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
    for (case, origin) in [("no-origin", None), ("evil", Some("https://evil.example"))] {
        let h = preflight(origin);
        let __a = !h
            .to_ascii_lowercase()
            .contains("access-control-allow-origin");
        assert!(__a, "{case}: {h}");
        assert!(!h.contains('*'), "{case}: {h}");
    }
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
    let __a = !h3
        .to_ascii_lowercase()
        .contains("access-control-allow-origin");
    assert!(__a, "{h3}");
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
