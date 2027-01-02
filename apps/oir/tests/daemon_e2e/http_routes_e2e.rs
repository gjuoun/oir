//! Real-binary HTTP route-contract e2e: OPTIONS preflight CORS before
//! auth, wrong-token 401 shape, HEAD content-type/empty body, single
//! session/events/jobs shapes, unknown session 404s and unknown route 404.
use super::http_e2e::http_raw::http_raw;
use super::support::{MockMode, daemon_info, run_ok, setup};
use serde_json::{Value, json};
use std::time::Duration;

fn raw_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> (String, String) {
    let mut req = format!("{method} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n");
    for (name, value) in headers {
        req.push_str(&format!("{name}: {value}\r\n"));
    }
    req.push_str("connection: close\r\n\r\n");
    http_raw(port, &req, timeout)
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn get_json(port: u16, path: &str, headers: &[(&str, &str)]) -> (String, Value) {
    let (head, body) = raw_request(port, "GET", path, headers, Duration::from_secs(5));
    let v: Value = serde_json::from_str(&body).unwrap_or_else(|e| panic!("{path}: {e}: {body}"));
    (head, v)
}

#[test]
fn daemon_http_routes_contract_e2e() {
    let (tree, _mock) = setup("routes", MockMode::Normal(Duration::from_millis(0)));
    run_ok(&tree, &["-p", "hi"]);
    let (port, token) = daemon_info(&tree);
    let auth = bearer(&token);
    let auth_hdr = [("authorization", auth.as_str())];
    // OPTIONS preflight: 204 + echoed loopback CORS origin, no auth required.
    let origin = "http://127.0.0.1:5173";
    let (head, body) = raw_request(
        port,
        "OPTIONS",
        "/api/sessions",
        &[("origin", origin)],
        Duration::from_secs(5),
    );
    assert!(head.contains("204"), "OPTIONS preflight: {head}");
    assert!(!head.contains("401"), "OPTIONS must precede auth: {head}");
    let low = head.to_ascii_lowercase();
    assert!(
        low.contains(&format!("access-control-allow-origin: {origin}")),
        "CORS origin not echoed: {head}"
    );
    assert!(body.is_empty(), "OPTIONS body: {body}");
    // Wrong bearer token -> 401 JSON with WWW-Authenticate: Bearer.
    let (head, v) = get_json(
        port,
        "/api/sessions",
        &[("authorization", "Bearer wrong-token")],
    );
    assert!(head.contains("401"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("www-authenticate: bearer"),
        "{head}"
    );
    assert_eq!(v, json!({"error": "unauthorized"}));
    // HEAD: 200, JSON content-type, empty body.
    let (head, body) = raw_request(
        port,
        "HEAD",
        "/api/sessions",
        &auth_hdr,
        Duration::from_secs(1),
    );
    assert!(head.contains("200"), "HEAD sessions: {head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: application/json"),
        "HEAD content-type: {head}"
    );
    assert!(body.is_empty(), "HEAD body must be empty: {body}");
    // GET sessions list -> saved session id.
    let (head, list) = get_json(port, "/api/sessions", &auth_hdr);
    assert!(head.contains("200"), "{head}");
    let sid = list["sessions"][0]["id"]
        .as_str()
        .expect("session id")
        .to_owned();
    // Single-session shape.
    let (head, one) = get_json(port, &format!("/api/sessions/{sid}"), &auth_hdr);
    assert!(head.contains("200"), "{head}");
    assert_eq!(one["id"], sid, "{one}");
    assert!(one["n_events"].as_i64().is_some_and(|n| n > 0), "{one}");
    assert!(one["created_ns"].as_i64().is_some_and(|n| n > 0), "{one}");
    // Events page shape.
    let (head, evs) = get_json(
        port,
        &format!("/api/sessions/{sid}/events?since_seq=0&limit=1"),
        &auth_hdr,
    );
    assert!(head.contains("200"), "{head}");
    assert_eq!(evs["session_id"], sid, "{evs}");
    assert!(
        evs["events"].as_array().is_some_and(|a| !a.is_empty()),
        "{evs}"
    );
    // Jobs shape.
    let (head, jobs) = get_json(port, &format!("/api/sessions/{sid}/jobs"), &auth_hdr);
    assert!(head.contains("200"), "{head}");
    assert_eq!(jobs["root_session"], sid, "{jobs}");
    assert!(jobs["jobs"].is_array(), "{jobs}");
    assert!(jobs["tree"].is_array(), "{jobs}");
    // Unknown session -> 404 on session, events and jobs.
    let missing = json!({"error": "unknown session: no-such-session"});
    for path in [
        "/api/sessions/no-such-session",
        "/api/sessions/no-such-session/events",
        "/api/sessions/no-such-session/jobs",
    ] {
        let (head, v) = get_json(port, path, &auth_hdr);
        assert!(head.contains("404"), "{path}: {head}");
        assert_eq!(v, missing, "{path}");
    }
    // Unknown route -> 404 not found.
    let (head, v) = get_json(port, "/api/nope", &auth_hdr);
    assert!(head.contains("404"), "{head}");
    assert_eq!(v, json!({"error": "not found"}));
}
