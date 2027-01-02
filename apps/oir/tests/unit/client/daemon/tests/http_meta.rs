//! Health and version meta routes: auth, JSON shapes, HEAD no body,
//! 405 with token, unknown /api path still 404.
use super::tests::{Fixture, TOKEN, body_json, get, request};
use crate::client::daemon::proto::VERSION;
fn raw(port: u16, method: &str, path: &str, auth: bool) -> (String, String) {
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
#[test]
fn health_and_version_require_auth_and_return_json() {
    let f = Fixture::new();
    for path in ["/api/health", "/api/version"] {
        let (h, _) = get(f.port(), path, false);
        assert!(h.contains("401"), "{path}: {h}");
        assert!(
            h.to_ascii_lowercase().contains("www-authenticate: bearer"),
            "{path}: {h}"
        );
        let (h, body) = get(f.port(), path, true);
        assert!(h.contains("200"), "{path}: {h}");
        let v = body_json(&body);
        assert_eq!(v["version"], VERSION, "{path}: {v}");
        if path == "/api/health" {
            assert_eq!(v["status"], "ok", "{v}");
        } else {
            assert!(v.get("status").is_none(), "{v}");
        }
    }
}
#[test]
fn health_and_version_head_has_no_body() {
    let f = Fixture::new();
    for path in ["/api/health", "/api/version"] {
        let (h, body) = raw(f.port(), "HEAD", path, true);
        assert!(h.contains("200"), "{path}: {h}");
        assert!(
            h.to_ascii_lowercase()
                .contains("content-type: application/json"),
            "{path}: {h}"
        );
        assert!(body.is_empty(), "{path} HEAD body={body}");
    }
}
#[test]
fn health_and_version_post_is_405_with_token_401_without() {
    let f = Fixture::new();
    for path in ["/api/health", "/api/version"] {
        let (h, _) = raw(f.port(), "POST", path, false);
        assert!(h.contains("401"), "{path} no token: {h}");
        let (h, body) = raw(f.port(), "POST", path, true);
        assert!(h.contains("405"), "{path} token: {h}");
        assert_eq!(body_json(&body)["error"], "method not allowed");
    }
}
#[test]
fn unknown_api_path_still_404_and_options_on_any_path_204() {
    let f = Fixture::new();
    for auth in [false, true] {
        let (h, body) = get(f.port(), "/api/nope", auth);
        assert!(h.contains("404"), "auth={auth}: {h}");
        assert_eq!(body_json(&body)["error"], "not found");
    }
    let (h, _) = raw(f.port(), "OPTIONS", "/api/health", false);
    assert!(h.contains("204"), "{h}");
    assert!(
        !h.to_ascii_lowercase()
            .contains("access-control-allow-origin"),
        "{h}"
    );
    let pre = request(
        f.port(),
        "OPTIONS /api/health HTTP/1.1\r\nhost: x\r\norigin: http://127.0.0.1:5173\r\n\r\n",
    );
    assert!(pre.0.contains("204"), "{}", pre.0);
    assert!(
        pre.0
            .to_ascii_lowercase()
            .contains("access-control-allow-origin: http://127.0.0.1:5173"),
        "{}",
        pre.0
    );
}
