//! Shared fixtures for the daemon integration tests: temp tree, mock SSE
//! server, and real-binary spawn helpers (sync fixtures live in
//! e2e_support::sync, shared with nonblocking_e2e).
use crate::e2e::sync::{SyncServer, read_request_sync};
pub(crate) use crate::e2e::sync::{
    SyncTree as TempTree, run_sync as run_oir, spawn_sync as spawn_oir,
};
use std::io::Write;
use std::net::TcpStream;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::{fs, thread};
#[derive(Clone, Copy)]
pub enum MockMode {
    Normal(Duration),
    HoldAfterDelta,
}
/// Minimal SSE completions server (one request per connection).
pub struct MockSse {
    pub port: u16,
    pub requests: Arc<AtomicUsize>,
    #[allow(dead_code)]
    server: SyncServer,
}
impl MockSse {
    pub fn start(mode: MockMode) -> Self {
        let requests = Arc::new(AtomicUsize::new(0));
        let req = requests.clone();
        let server = SyncServer::start(move |mut stream: TcpStream| {
            let _ = handle_conn(&mut stream, mode, &req);
        });
        Self {
            port: server.port,
            requests,
            server,
        }
    }
}
fn handle_conn(
    stream: &mut TcpStream,
    mode: MockMode,
    requests: &AtomicUsize,
) -> std::io::Result<()> {
    let _ = read_request_sync(stream);
    requests.fetch_add(1, Ordering::SeqCst);
    let first_text = match mode {
        MockMode::Normal(_) => "e2e-ok",
        MockMode::HoldAfterDelta => "partial",
    };
    let c1 = serde_json::json!({"id": "e2e", "model": "group/flash", "choices": [{"delta":
    {"role": "assistant", "content": first_text}, "finish_reason": null}], "usage": null});
    let c2 = serde_json::json!({"id": "e2e", "model": "group/flash", "choices": [{"delta": {},
    "finish_reason": "stop"}], "usage": null});
    let c3 = serde_json::json!({"id": "e2e", "model": "group/flash", "choices": [], "usage":
    {"prompt_tokens": 3, "completion_tokens": 2}});
    let first = format!("data: {c1}\n\n");
    let rest = format!("data: {c2}\n\ndata: {c3}\n\ndata: [DONE]\n\n");
    let headers = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        first.len() + rest.len()
    );
    stream.write_all(headers.as_bytes())?;
    stream.flush()?;
    match mode {
        MockMode::Normal(delay) => {
            thread::sleep(delay);
            stream.write_all((first + &rest).as_bytes())?;
        }
        MockMode::HoldAfterDelta => {
            stream.write_all(first.as_bytes())?;
            stream.flush()?;
            thread::sleep(Duration::from_millis(1500));
            let _ = stream.write_all(rest.as_bytes());
        }
    }
    stream.flush()
}
/// Poll-wait until `path` parses as JSON (5 s deadline).
pub fn wait_json(path: &std::path::Path) -> serde_json::Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        {
            return v;
        }
        let __a = std::time::Instant::now() < deadline;
        assert!(__a, "timed out waiting for {}", path.display());
        thread::sleep(Duration::from_millis(20));
    }
}
/// (port, token) from the daemon-written daemon.json.
pub fn daemon_info(tree: &TempTree) -> (u16, String) {
    let info = wait_json(&tree.cfg().join("daemon.json"));
    let port = u16::try_from(info["port"].as_u64().expect("daemon.json port"))
        .expect("daemon.json port in range");
    let __c1 = info["token"].as_str().expect("daemon.json token");
    let token = __c1.to_owned();
    (port, token)
}
pub fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}
pub fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
/// Temp tree + mock + config in one call.
pub fn setup(tag: &str, mode: MockMode) -> (TempTree, MockSse) {
    let tree = TempTree::new("oir-daemon-e2e", tag);
    let mock = MockSse::start(mode);
    tree.write_config(mock.port);
    (tree, mock)
}
/// Run oir and assert success.
pub fn run_ok(tree: &TempTree, args: &[&str]) -> Output {
    let out = run_oir(tree, args);
    assert!(out.status.success(), "run failed: {}", stderr_of(&out));
    out
}
