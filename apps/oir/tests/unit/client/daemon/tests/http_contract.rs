//! Characterization tests pinning transport-level contract details:
//! error JSON shapes/content-types, CORS headers on GET and preflight,
//! auth-before-method ordering, trailing-segment dispatch, path decode,
//! and bounded HttpHandle::stop with an idle SSE stream open.
use super::tests::{Fixture, TOKEN, body_json, get, header, request};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
fn raw_method(port: u16, method: &str, path: &str, auth: bool) -> (String, String) {
    let auth_line = if auth {
        format!("authorization: Bearer {TOKEN}\r\n")
    } else {
        String::new()
    };
    request(
        port,
        &format!(
            "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{auth_line}content-length: 0\r\nconnection: close\r\n\r\n"
        ),
    )
}
fn is_json(h: &str) -> bool {
    h.to_ascii_lowercase()
        .contains("content-type: application/json")
}
#[test]
fn error_shapes_status_codes_and_content_types() {
    let f = Fixture::new();
    let (h, body) = get(f.port(), "/api/sessions", false);
    assert!(h.contains("401"), "{h}");
    assert!(is_json(&h), "{h}");
    assert!(
        h.to_ascii_lowercase().contains("www-authenticate: bearer"),
        "{h}"
    );
    assert_eq!(body_json(&body)["error"], "unauthorized");
    let (h, body) = get(f.port(), "/api/sessions?limit=abc", true);
    assert!(h.contains("400"), "{h}");
    assert!(is_json(&h), "{h}");
    assert_eq!(body_json(&body)["error"], "invalid query");
    let (h, body) = get(
        f.port(),
        &format!("/api/sessions/{}/events?since_seq=x", f.sid),
        true,
    );
    assert!(h.contains("400"), "{h}");
    assert_eq!(body_json(&body)["error"], "invalid query");
    let (h, body) = request(
        f.port(),
        &format!(
            "GET /api/stream HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\nlast-event-id: nope\r\nconnection: close\r\n\r\n"
        ),
    );
    assert!(h.contains("400"), "{h}");
    assert!(is_json(&h), "{h}");
    assert_eq!(body_json(&body)["error"], "invalid Last-Event-ID header");
    let (h, body) = get(f.port(), "/api/stream?since_seq=1", true);
    assert!(h.contains("400"), "{h}");
    let msg = body_json(&body)["error"].as_str().unwrap_or("").to_owned();
    assert!(
        msg.starts_with("since_seq is a per-session cursor:"),
        "{msg}"
    );
    // Percent-decoded path id, plus stays plus (not space).
    let (h, body) = get(f.port(), "/api/sessions/nope%20x%2Fy/events", true);
    assert!(h.contains("404"), "{h}");
    assert!(is_json(&h), "{h}");
    assert_eq!(body_json(&body)["error"], "unknown session: nope x/y");
    let (h, body) = get(f.port(), "/api/sessions/a+b%20c", true);
    assert!(h.contains("404"), "{h}");
    assert_eq!(body_json(&body)["error"], "unknown session: a+b c");
    let (h, body) = get(f.port(), "/api/nope", true);
    assert!(h.contains("404"), "{h}");
    assert!(is_json(&h), "{h}");
    assert_eq!(body_json(&body)["error"], "not found");
    let (h, body) = get(f.port(), "/api/nope", false);
    assert!(h.contains("404"), "{h}");
    assert_eq!(body_json(&body)["error"], "not found");
}
#[test]
fn auth_is_enforced_before_method_checks() {
    let f = Fixture::new();
    for path in [
        "/api/sessions",
        "/api/health",
        "/api/version",
        "/api/stream",
    ] {
        let (h, body) = raw_method(f.port(), "POST", path, false);
        assert!(h.contains("401"), "{path}: {h}");
        assert!(is_json(&h), "{path}: {h}");
        assert_eq!(body_json(&body)["error"], "unauthorized", "{path}");
        let (h, body) = raw_method(f.port(), "POST", path, true);
        assert!(h.contains("405"), "{path}: {h}");
        assert!(is_json(&h), "{path}: {h}");
        assert_eq!(body_json(&body)["error"], "method not allowed", "{path}");
    }
}
#[test]
fn cors_headers_on_get_and_preflight() {
    let f = Fixture::new();
    let send = |method: &str, path: &str, origin: Option<&str>| {
        let origin_line = origin.map_or_else(String::new, |o| format!("origin: {o}\r\n"));
        let auth = format!("authorization: Bearer {TOKEN}\r\n");
        request(
            f.port(),
            &format!("{method} {path} HTTP/1.1\r\nhost: x\r\n{origin_line}{auth}connection: close\r\n\r\n"),
        )
        .0
    };
    for origin in [
        "http://localhost",
        "http://localhost:5173",
        "http://127.0.0.1",
        "http://127.0.0.1:9",
        "http://[::1]",
        "http://[::1]:5173",
        "http://::1",
    ] {
        for (method, path) in [
            ("GET", "/api/sessions"),
            ("OPTIONS", "/api/sessions"),
            ("OPTIONS", "/any/path"),
        ] {
            let h = send(method, path, Some(origin));
            let low = h.to_ascii_lowercase();
            assert!(
                low.contains(&format!(
                    "access-control-allow-origin: {}",
                    origin.to_ascii_lowercase()
                )),
                "{method} {path} {origin}: {h}"
            );
            assert!(
                low.contains("access-control-allow-methods: get, options"),
                "{h}"
            );
            assert!(
                low.contains(
                    "access-control-allow-headers: authorization, content-type, last-event-id"
                ),
                "{h}"
            );
            assert!(low.contains("vary: origin"), "{h}");
            if method == "OPTIONS" {
                assert!(h.contains("204"), "{h}");
            }
        }
    }
    for origin in [
        None,
        Some("https://evil.example"),
        Some("http://localhost:5173@evil.example"),
        Some("http://127.0.0.1:9@evil.example"),
        Some("http://[::1]:5173@evil.example"),
        Some("http://[::1]junk"),
        Some("http://[::1]:5173junk"),
        Some("http://[::1]:"),
    ] {
        for (method, path) in [
            ("GET", "/api/sessions"),
            ("OPTIONS", "/api/sessions"),
            ("OPTIONS", "/any/path"),
        ] {
            let h = send(method, path, origin);
            assert!(
                !h.to_ascii_lowercase()
                    .contains("access-control-allow-origin"),
                "{method} {path} {origin:?}: {h}"
            );
            assert!(!h.contains('*'), "{h}");
        }
    }
}
#[test]
fn trailing_segment_dispatch_and_empty_id_fallback() {
    let f = Fixture::new();
    let sid = f.sid.clone();
    for path in [
        format!("/api/sessions/{sid}/events"),
        format!("/api/sessions/{sid}/events/"),
        format!("/api/sessions/{sid}/events/extra"),
        format!("/api/sessions/{sid}/events/extra/more"),
    ] {
        let (h, body) = get(f.port(), &path, true);
        assert!(h.contains("200"), "{path}: {h}");
        let v = body_json(&body);
        assert_eq!(v["session_id"], sid, "{path}: {v}");
        assert_eq!(v["events"].as_array().unwrap().len(), 3, "{path}: {v}");
    }
    for path in [
        format!("/api/sessions/{sid}/jobs"),
        format!("/api/sessions/{sid}/jobs/extra"),
    ] {
        let (h, body) = get(f.port(), &path, true);
        assert!(h.contains("200"), "{path}: {h}");
        assert_eq!(body_json(&body)["root_session"], sid, "{path}");
    }
    let (h, _) = get(f.port(), &format!("/api/sessions/{sid}/bogus"), false);
    assert!(h.contains("404"), "{h}");
    let (h, body) = get(f.port(), &format!("/api/sessions/{sid}/bogus"), true);
    assert!(h.contains("404"), "{h}");
    assert_eq!(body_json(&body)["error"], "not found");
    // Empty path id is an unmatched route: fallback 404 without auth.
    let (h, body) = get(f.port(), "/api/sessions//events", false);
    assert!(h.contains("404"), "{h}");
    assert_eq!(body_json(&body)["error"], "not found");
}
#[test]
fn head_api_returns_headers_without_body() {
    let f = Fixture::new();
    for path in ["/api/sessions", "/api/sessions/nope123"] {
        let (h, body) = raw_method(f.port(), "HEAD", path, true);
        assert!(h.contains("200") || h.contains("404"), "{path}: {h}");
        assert!(
            h.to_ascii_lowercase().contains("content-length:"),
            "{path}: {h}"
        );
        assert!(body.is_empty(), "{path} HEAD body={body}");
    }
}
#[test]
fn head_content_length_equals_get_length() {
    let f = Fixture::new();
    for path in ["/api/sessions", "/api/health", "/api/version"] {
        let (gh, gbody) = get(f.port(), path, true);
        assert!(gh.contains("200"), "{path}: {gh}");
        let (hh, hbody) = raw_method(f.port(), "HEAD", path, true);
        assert!(hh.contains("200"), "{path}: {hh}");
        let get_len = header(&gh, "content-length").unwrap_or_default();
        assert_eq!(get_len, gbody.len().to_string(), "{path}: {gh}");
        assert_eq!(
            get_len,
            header(&hh, "content-length").unwrap_or_default(),
            "{path}: GET {gh} HEAD {hh}"
        );
        assert!(hbody.is_empty(), "{path}: HEAD body={hbody}");
    }
}
#[test]
fn head_api_stream_sends_sse_headers_without_length_or_body() {
    let f = Fixture::new();
    let (h, body) = raw_method(f.port(), "HEAD", "/api/stream", true);
    assert!(h.contains("200"), "{h}");
    let low = h.to_ascii_lowercase();
    assert!(low.contains("content-type: text/event-stream"), "{h}");
    assert!(low.contains("cache-control: no-cache"), "{h}");
    // http_stream builds the HEAD response directly with no length; axum's
    // top-level route then sets content-length from the empty body size hint,
    // so HEAD /api/stream reports 0 (unlike buffered routes, which pin the
    // would-be GET length).
    assert_eq!(header(&h, "content-length").as_deref(), Some("0"), "{h}");
    assert!(!low.contains("transfer-encoding"), "{h}");
    assert!(body.is_empty(), "HEAD stream body={body}");
}
#[test]
fn stop_terminates_bounded_with_idle_sse_stream() {
    let mut f = Fixture::new();
    let mut s = TcpStream::connect(("127.0.0.1", f.port())).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    s.write_all(
        format!("GET /api/stream HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut text = String::new();
    while Instant::now() < deadline && !text.contains("text/event-stream") {
        if let Ok(n) = s.read(&mut buf) {
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    }
    assert!(text.contains("text/event-stream"), "{text}");
    let handle = f.take_handle().expect("handle");
    let start = Instant::now();
    handle.stop();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "stop took {:?} with idle SSE open",
        start.elapsed()
    );
    drop(s);
}
