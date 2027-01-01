//! Sync (std-thread) fixtures shared by daemon_e2e and nonblocking_e2e:
//! temp tree with daemon cleanup, oir spawn helpers, a generic TCP
//! mock server loop, and sync HTTP request reading.
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use std::{fs, thread};
static COUNTER: AtomicUsize = AtomicUsize::new(0);
/// Temp config/work tree with daemon cleanup on drop.
pub(crate) struct SyncTree {
    pub root: PathBuf,
}
impl SyncTree {
    pub(crate) fn new(prefix: &str, name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("{prefix}-{}-{name}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg")).expect("cfg dir");
        fs::create_dir_all(root.join("work")).expect("work dir");
        Self { root }
    }
    pub(crate) fn cfg(&self) -> PathBuf {
        self.root.join("cfg")
    }
    pub(crate) fn work(&self) -> PathBuf {
        self.root.join("work")
    }
    pub(crate) fn write_config(&self, port: u16) {
        let base = format!("http://127.0.0.1:{port}/v1");
        let cfg = serde_json::json!({"model": "group/flash", "providers": {"acme": {"api":
        "openai-compatible", "base_url": base, "api_key": "test-key"}}, "models": {"group/flash":
        {"provider": "acme"}}});
        fs::write(self.cfg().join("config.json"), cfg.to_string()).expect("config");
    }
    pub(crate) fn daemon_pid(&self) -> Option<i32> {
        fs::read_to_string(self.cfg().join("daemon.pid"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }
    pub(crate) fn log_text(&self) -> String {
        fs::read_to_string(self.cfg().join("daemon.log")).unwrap_or_default()
    }
}
impl Drop for SyncTree {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
        let _ = fs::remove_file(oir::client::daemon::paths::socket_path(&self.cfg()));
        let _ = fs::remove_dir_all(&self.root);
    }
}
/// Base command to spawn the real oir binary in a SyncTree.
pub(crate) fn base_command(tree: &SyncTree, args: &[&str]) -> Command {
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
/// Runs one oir invocation to completion.
pub(crate) fn run_sync(tree: &SyncTree, args: &[&str]) -> Output {
    base_command(tree, args).output().expect("spawn oir")
}
/// Spawns one oir invocation (caller waits for the child).
pub(crate) fn spawn_sync(tree: &SyncTree, args: &[&str]) -> Child {
    base_command(tree, args).spawn().expect("spawn oir")
}
/// Read one HTTP request (head + content-length body) from a sync stream.
pub(crate) fn read_request_sync(stream: &mut TcpStream) -> String {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
            let __g0 = head.lines().find_map(|l| l.strip_prefix("content-length:"));
            let len: usize = __g0.and_then(|v| v.trim().parse().ok()).unwrap_or(0);
            if buf.len() >= pos + 4 + len {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}
/// Thread-per-connection mock server: handler owns each accepted stream.
pub(crate) struct SyncServer {
    pub port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}
impl SyncServer {
    pub(crate) fn start<F>(handler: F) -> Self
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handler = Arc::new(handler);
        let handle = thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handler = handler.clone();
                        thread::spawn(move || handler(stream));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
        }
    }
}
impl Drop for SyncServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
