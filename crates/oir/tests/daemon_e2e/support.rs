//! Shared fixtures for the daemon integration tests: temp tree, mock SSE
//! server, and real-binary spawn helpers.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Temp config/work tree with daemon cleanup on drop.
pub struct TempTree {
    pub root: PathBuf,
}

impl TempTree {
    pub fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("oir-daemon-e2e-{}-{name}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg")).expect("cfg dir");
        fs::create_dir_all(root.join("work")).expect("work dir");
        Self { root }
    }

    pub fn cfg(&self) -> PathBuf {
        self.root.join("cfg")
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn write_config(&self, port: u16) {
        let base = format!("http://127.0.0.1:{port}/v1");
        let cfg = serde_json::json!({
            "model": "group/flash",
            "providers": {"acme": {"api": "openai-compatible", "base_url": base, "api_key": "test-key"}},
            "models": {"group/flash": {"provider": "acme"}}
        });
        fs::write(self.cfg().join("config.json"), cfg.to_string()).expect("config");
    }

    pub fn daemon_pid(&self) -> Option<i32> {
        fs::read_to_string(self.cfg().join("daemon.pid"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    pub fn log_text(&self) -> String {
        fs::read_to_string(self.cfg().join("daemon.log")).unwrap_or_default()
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
        let _ = fs::remove_file(oir::client::daemon::paths::socket_path(&self.cfg()));
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[derive(Clone, Copy)]
pub enum MockMode {
    Normal(Duration),
    HoldAfterDelta,
}

/// Minimal SSE completions server (one request per connection).
pub struct MockSse {
    pub port: u16,
    pub requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockSse {
    pub fn start(mode: MockMode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let req2 = requests.clone();
        let stop2 = stop.clone();
        let handle = thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let req = req2.clone();
                        thread::spawn(move || {
                            let _ = handle_conn(&mut stream, mode, &req);
                        });
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            requests,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockSse {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_conn(
    stream: &mut TcpStream,
    mode: MockMode,
    requests: &AtomicUsize,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = [0u8; 8192];
    let mut seen = Vec::new();
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        seen.extend_from_slice(&buf[..n]);
        if let Some(pos) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&seen[..pos]).to_ascii_lowercase();
            let len = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let have = seen.len() - (pos + 4);
            if have >= len {
                break;
            }
        }
    }
    requests.fetch_add(1, Ordering::SeqCst);
    let first_text = match mode {
        MockMode::Normal(_) => "e2e-ok",
        MockMode::HoldAfterDelta => "partial",
    };
    let c1 = serde_json::json!({
        "id": "e2e", "model": "group/flash",
        "choices": [{"delta": {"role": "assistant", "content": first_text}, "finish_reason": null}],
        "usage": null
    });
    let c2 = serde_json::json!({
        "id": "e2e", "model": "group/flash",
        "choices": [{"delta": {}, "finish_reason": "stop"}], "usage": null
    });
    let c3 = serde_json::json!({
        "id": "e2e", "model": "group/flash", "choices": [],
        "usage": {"prompt_tokens": 3, "completion_tokens": 2}
    });
    let first = format!("data: {c1}\n\n");
    let rest = format!("data: {c2}\n\ndata: {c3}\n\ndata: [DONE]\n\n");
    let full_len = first.len() + rest.len();
    let headers = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {full_len}\r\nconnection: close\r\n\r\n"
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

/// Runs one oir invocation to completion and captures its output.
pub fn run_oir(tree: &TempTree, args: &[&str]) -> Output {
    base_command(tree, args).output().expect("spawn oir")
}

/// Spawns one oir invocation (caller waits for the child).
pub fn spawn_oir(tree: &TempTree, args: &[&str]) -> Child {
    base_command(tree, args).spawn().expect("spawn oir")
}

fn base_command(tree: &TempTree, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oir"));
    cmd.args(args)
        .current_dir(tree.work())
        .env("OIR_CONFIG_DIR", tree.cfg())
        .env("HOME", &tree.root)
        .env("XDG_CONFIG_HOME", tree.root.join("xdg"))
        .env("XDG_DATA_HOME", tree.root.join("data"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}
