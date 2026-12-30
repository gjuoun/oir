//! Real-binary HTTP e2e: after a normal daemon run, the loopback
//! HTTP+SSE API is reachable via the port/token in daemon.json,
//! rejects missing tokens with 401, and serves session/event JSON.
//! Raw TCP only (dev-deps have no reqwest).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::support::{MockMode, MockSse, TempTree, run_oir};

fn raw_get(port: u16, path: &str, token: Option<&str>) -> (String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect http");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let auth = token.map_or_else(String::new, |t| format!("authorization: Bearer {t}\r\n"));
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{auth}connection: close\r\n\r\n")
            .as_bytes(),
    )
    .expect("write");
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let deadline = Instant::now() + Duration::from_secs(5);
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
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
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

#[test]
fn daemon_http_api_serves_sessions_and_events() {
    let tree = TempTree::new("http");
    let mock = MockSse::start(MockMode::Normal(Duration::from_millis(0)));
    tree.write_config(mock.port);
    let out = run_oir(&tree, &["-p", "hi"]);
    assert!(
        out.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // daemon.json (written by the daemon) carries addr/port/token.
    let json_path = tree.cfg().join("daemon.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut info = Value::Null;
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&json_path)
            && let Ok(v) = serde_json::from_str::<Value>(&text)
        {
            info = v;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let port = u16::try_from(info["port"].as_u64().expect("daemon.json port"))
        .expect("daemon.json port in range");
    let token = info["token"]
        .as_str()
        .expect("daemon.json token")
        .to_owned();
    assert!(port > 0);
    assert_eq!(info["addr"], format!("127.0.0.1:{port}"));

    // The global registry at $HOME/.oir/daemon.json (OIR-191) carries
    // the same port/token plus socket/version/started_at.
    let registry_path = tree.root.join(".oir").join("daemon.json");
    let registry_text =
        std::fs::read_to_string(&registry_path).expect("global daemon.json written");
    let registry: Value = serde_json::from_str(&registry_text).expect("registry json");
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
        let mode = std::fs::metadata(&registry_path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "daemon.json must be 0600");
    }

    // No token -> 401; with token -> session list JSON.
    let (h401, _) = raw_get(port, "/api/sessions", None);
    assert!(h401.contains("401"), "{h401}");
    let (h, body) = raw_get(port, "/api/sessions", Some(&token));
    assert!(h.contains("200"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("sessions json");
    let sid = v["sessions"][0]["id"]
        .as_str()
        .expect("session id")
        .to_owned();

    let (h, body) = raw_get(
        port,
        &format!("/api/sessions/{sid}/events?since_seq=0&limit=2"),
        Some(&token),
    );
    assert!(h.contains("200"), "{h}");
    let v: Value = serde_json::from_str(&body).expect("events json");
    assert!(v["events"].as_array().is_some_and(|a| !a.is_empty()), "{v}");
    assert_eq!(v["session_id"], sid);
}
