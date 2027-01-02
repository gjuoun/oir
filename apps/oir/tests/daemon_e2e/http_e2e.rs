//! Real-binary HTTP e2e: after a normal daemon run, the loopback
//! HTTP+SSE API is reachable via the port/token in daemon.json,
//! rejects missing tokens with 401, and serves session/event JSON.
//! Raw TCP only (dev-deps have no reqwest).
use super::support::{MockMode, daemon_info, run_ok, setup, wait_json};
use serde_json::Value;
use std::time::Duration;
#[path = "../e2e_support/http_raw.rs"]
pub(super) mod http_raw;
use http_raw::http_raw;

fn raw_get(port: u16, path: &str, token: Option<&str>) -> (String, String) {
    let auth = token.map_or_else(String::new, |t| format!("authorization: Bearer {t}\r\n"));
    let req = format!("GET {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{auth}connection: close\r\n\r\n");
    http_raw(port, &req, Duration::from_secs(5))
}
#[test]
fn daemon_http_api_serves_sessions_and_events() {
    let (tree, _mock) = setup("http", MockMode::Normal(Duration::from_millis(0)));
    run_ok(&tree, &["-p", "hi"]);
    let (port, token) = daemon_info(&tree);
    let info = wait_json(&tree.cfg().join("daemon.json"));
    assert!(port > 0);
    assert_eq!(info["addr"], format!("127.0.0.1:{port}"));
    // Global registry (OIR-191): same port/token + socket/version/started_at.
    let registry_path = tree.root.join(".oir").join("daemon.json");
    let registry = wait_json(&registry_path);
    assert_eq!(registry["port"], port);
    assert_eq!(registry["token"], token);
    assert!(registry["pid"].as_u64().is_some_and(|p| p > 0));
    assert!(
        registry["socket"]
            .as_str()
            .is_some_and(|s| s.contains("daemon.sock"))
    );
    assert!(registry["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(registry["started_at"].as_i64().is_some_and(|t| t > 0));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let __c1 = std::fs::metadata(&registry_path).unwrap();
        let mode = __c1.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "daemon.json must be 0600");
    }
    for (path, want_status) in [("/api/health", "ok"), ("/api/version", "")] {
        let (h, _) = raw_get(port, path, None);
        assert!(h.contains("401"), "{path}: {h}");
        let (h, body) = raw_get(port, path, Some(&token));
        assert!(h.contains("200"), "{path}: {h}");
        let v: Value = serde_json::from_str(&body).expect("meta json");
        assert_eq!(v["version"], "0.0.16", "{path}: {v}");
        if want_status.is_empty() {
            assert!(v.get("status").is_none(), "{path}: {v}");
        } else {
            assert_eq!(v["status"], want_status, "{path}: {v}");
        }
    }
    let (h401, _) = raw_get(port, "/api/sessions", None);
    assert!(h401.contains("401"), "{h401}");
    let raw_post = |auth: Option<&str>| {
        let a = auth.map_or_else(String::new, |t| format!("authorization: Bearer {t}\r\n"));
        let req = format!(
            "POST /api/sessions HTTP/1.1\r\nhost: 127.0.0.1\r\n{a}content-length: 0\r\nconnection: close\r\n\r\n"
        );
        http_raw(port, &req, Duration::from_secs(5))
    };
    let (h, body) = raw_post(None);
    assert!(h.contains("401"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("401 json");
    assert_eq!(v["error"], "unauthorized");
    let (h, body) = raw_post(Some(&token));
    assert!(h.contains("405"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("405 json");
    assert_eq!(v["error"], "method not allowed");
    let (h, body) = raw_get(port, "/api/nope", Some(&token));
    assert!(h.contains("404"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("404 json");
    assert_eq!(v["error"], "not found");
    let (h, body) = raw_get(port, "/api/sessions", Some(&token));
    assert!(h.contains("200"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("sessions json");
    let __c1 = v["sessions"][0]["id"].as_str().expect("session id");
    let sid = __c1.to_owned();
    let __a0 = port;
    let __a1 = &format!("/api/sessions/{sid}/events?since_seq=0&limit=2");
    let (h, body) = raw_get(__a0, __a1, Some(&token));
    assert!(h.contains("200"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("events json");
    assert!(v["events"].as_array().is_some_and(|a| !a.is_empty()), "{v}");
    assert_eq!(v["session_id"], sid);
}
