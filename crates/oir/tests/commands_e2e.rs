//! Real-subprocess e2e for custom slash commands (OIR-37): spawn the
//! built oir binary against a mock completions-SSE provider and assert
//! on the request bodies it actually sent.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new(test: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oir-commands-e2e-{}-{test}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg/commands")).expect("cfg commands");
        fs::create_dir_all(root.join("work/.oir/commands")).expect("work commands");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, content).expect("write fixture");
    }

    fn cfg(&self) -> PathBuf {
        self.root.join("cfg")
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        if let Ok(pid) = fs::read_to_string(self.cfg().join("daemon.pid")) {
            let _ = Command::new("kill").args(["-9", pid.trim()]).status();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct MockServer {
    port: u16,
    bodies: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_bodies = bodies.clone();
        let thread_stop = stop.clone();
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => handle_conn(stream, &thread_bodies),
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            bodies,
            stop,
            handle: Some(handle),
        }
    }

    fn last_body(&self) -> Option<String> {
        self.bodies.lock().expect("bodies").last().cloned()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_conn(stream: TcpStream, bodies: &Arc<Mutex<Vec<String>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    bodies
        .lock()
        .expect("bodies")
        .push(String::from_utf8_lossy(&body).into_owned());

    let payload = sse_payload();
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    let mut writer = stream;
    let _ = writer.write_all(response.as_bytes());
    let _ = writer.flush();
}

fn sse_payload() -> String {
    let chunks = [
        "{\"id\":\"e2e\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"e2e-ok\"},\"finish_reason\":null}],\"usage\":null}",
        "{\"id\":\"e2e\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":null}",
        "{\"id\":\"e2e\",\"model\":\"group/flash\",\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}",
    ];
    let mut out = String::new();
    for chunk in chunks {
        out.push_str("data: ");
        out.push_str(chunk);
        out.push_str("\n\n");
    }
    out.push_str("data: [DONE]\n\n");
    out
}

struct RunOutcome {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_oir(tree: &TempTree, server: &MockServer, prompt: &str) -> RunOutcome {
    let base_url = format!("http://127.0.0.1:{}/v1", server.port);
    let cfg = serde_json::json!({
        "model": "group/flash",
        "providers": {"magpie": {"api": "openai-compatible", "base_url": base_url, "api_key": "test-key"}},
        "models": {
            "group/flash": {"provider": "magpie"},
            "group/pinned": {"provider": "magpie"}
        }
    });
    tree.write("cfg/config.json", &cfg.to_string());
    let output = Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(["-p", prompt])
        .current_dir(tree.work())
        .env("OIR_CONFIG_DIR", tree.cfg())
        .env("XDG_CONFIG_HOME", tree.root.join("xdg"))
        .env("XDG_DATA_HOME", tree.root.join("data"))
        .env("OIR_DAEMON_IDLE_MS", "300")
        .stdin(Stdio::null())
        .output()
        .expect("spawn oir");
    RunOutcome {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn assert_sent(server: &MockServer, outcome: &RunOutcome, expected: &str) {
    assert!(
        outcome.success,
        "oir failed; stdout: {} stderr: {}",
        outcome.stdout, outcome.stderr
    );
    let body = server.last_body().unwrap_or_else(|| {
        panic!(
            "no request reached the mock provider; stderr: {}",
            outcome.stderr
        )
    });
    assert!(
        body.contains(expected),
        "request body missing {expected:?}; body: {body}"
    );
}

#[test]
fn commands_e2e_user_layer_expands() {
    let tree = TempTree::new("user-layer");
    tree.write(
        "cfg/commands/foo.md",
        "---\ndescription: user foo\n---\nUSER-FOO all=[$ARGUMENTS] first=[$1]\n",
    );
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "/foo bar baz");
    assert_sent(&server, &outcome, "USER-FOO all=[bar baz] first=[bar]");
}

#[test]
fn commands_e2e_project_layer_overrides_user() {
    let tree = TempTree::new("override");
    tree.write(
        "cfg/commands/foo.md",
        "---\ndescription: user foo\n---\nUSER-FOO all=[$ARGUMENTS]\n",
    );
    tree.write(
        "work/.oir/commands/foo.md",
        "PROJECT-FOO all=[$ARGUMENTS]\n",
    );
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "/foo bar baz");
    assert_sent(&server, &outcome, "PROJECT-FOO all=[bar baz]");
    let body = server.last_body().expect("body");
    assert!(
        !body.contains("USER-FOO"),
        "user layer leaked into request: {body}"
    );
}

#[test]
fn commands_e2e_nested_name_expands() {
    let tree = TempTree::new("nested");
    tree.write(
        "cfg/commands/git/commit.md",
        "---\ndescription: commit helper\n---\nGIT-COMMIT args=[$ARGUMENTS]\n",
    );
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "/git:commit -m wip");
    assert_sent(&server, &outcome, "GIT-COMMIT args=[-m wip]");
}

#[test]
fn commands_e2e_unknown_name_sent_verbatim() {
    let tree = TempTree::new("unknown");
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "/nope keep me");
    assert_sent(&server, &outcome, "/nope keep me");
}

#[test]
fn commands_e2e_double_slash_sent_verbatim() {
    let tree = TempTree::new("double-slash");
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "//not-a-command");
    assert_sent(&server, &outcome, "//not-a-command");
}

#[test]
fn commands_e2e_model_pin_in_request_body() {
    let tree = TempTree::new("model-pin");
    tree.write(
        "cfg/commands/pin.md",
        "---\ndescription: pinned model\nmodel: group/pinned\n---\nPINNED-MARKER\n",
    );
    let server = MockServer::start();
    let outcome = run_oir(&tree, &server, "/pin");
    assert_sent(&server, &outcome, "PINNED-MARKER");
    let body = server.last_body().expect("body");
    assert!(
        body.contains("\"model\":\"group/pinned\""),
        "model pin missing from request body: {body}"
    );
}
