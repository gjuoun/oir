//! Real-binary e2e: a long foreground bash in one daemon session must not
//! block another session's model request (OIR-91).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("oir-nonblocking-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg")).unwrap();
        fs::create_dir_all(root.join("work")).unwrap();
        Self(root)
    }

    fn cfg(&self) -> PathBuf {
        self.0.join("cfg")
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
    }

    fn write_config(&self, port: u16) {
        let base = format!("http://127.0.0.1:{port}/v1");
        let cfg = serde_json::json!({
            "model": "group/flash",
            "providers": {"acme": {"api": "openai-compatible", "base_url": base, "api_key": "test-key"}},
            "models": {"group/flash": {"provider": "acme"}}
        });
        fs::write(self.cfg().join("config.json"), cfg.to_string()).unwrap();
    }

    fn daemon_pid(&self) -> Option<i32> {
        fs::read_to_string(self.cfg().join("daemon.pid"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
        let _ = fs::remove_file(oir::client::daemon::paths::socket_path(&self.cfg()));
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn base_cmd(tree: &Tree, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oir"));
    cmd.args(args)
        .current_dir(tree.work())
        .env("OIR_CONFIG_DIR", tree.cfg())
        .env("HOME", tree.0.clone())
        .env("XDG_CONFIG_HOME", tree.0.join("xdg"))
        .env("XDG_DATA_HOME", tree.0.join("data"))
        .stdin(Stdio::null());
    cmd
}

fn spawn_oir(tree: &Tree, args: &[&str]) -> Child {
    base_cmd(tree, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

struct Mock {
    port: u16,
    a_served: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Mock {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let a_served = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let served = a_served.clone();
        let stop2 = stop.clone();
        let handle = thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let served = served.clone();
                        thread::spawn(move || {
                            let _ = handle_conn(stream, &served);
                        });
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            a_served,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> String {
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
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if buf.len() >= pos + 4 + len {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn sse(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str("data: ");
        out.push_str(&c.to_string());
        out.push_str("\n\n");
    }
    out.push_str("data: [DONE]\n\n");
    out
}

fn text_sse(text: &str) -> String {
    sse(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

fn tool_sse(id: &str, name: &str, args: &serde_json::Value) -> String {
    let a = args.to_string();
    let (head, tail) = a.split_at(a.len() / 2);
    sse(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

fn handle_conn(mut stream: TcpStream, a_served: &AtomicUsize) -> std::io::Result<()> {
    let req = read_request(&mut stream);
    let body = req.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    let is_a = body.contains("session-a");
    let is_result = body.contains("\"tool_call_id\"") || body.contains("\"role\":\"tool\"");
    let (payload, delay) = if is_result {
        (text_sse("done-a"), Duration::from_millis(0))
    } else if is_a {
        let args = serde_json::json!({"command": "printf a; sleep 5"});
        (
            tool_sse("call_sleep", "bash", &args),
            Duration::from_millis(500),
        )
    } else {
        (text_sse("fast-b"), Duration::from_millis(500))
    };
    thread::sleep(delay);
    let resp = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()?;
    if is_a && !is_result {
        a_served.fetch_add(1, Ordering::SeqCst);
    }
    Ok(())
}

#[test]
fn daemon_bash_does_not_block_other_session() {
    let tree = Tree::new("bash-block");
    let mock = Mock::start();
    tree.write_config(mock.port);
    let a = spawn_oir(&tree, &["-p", "session-a"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while mock.a_served.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "mock never saw session A");
        thread::sleep(Duration::from_millis(10));
    }
    // Give the daemon a moment to receive A's tool call and start sleep 5.
    thread::sleep(Duration::from_millis(300));
    // serve status and a raw socket round-trip must answer while A sleeps.
    let status_started = Instant::now();
    let status = base_cmd(&tree, &["serve", "status"]).output().unwrap();
    let status_out = String::from_utf8_lossy(&status.stdout);
    assert!(status.status.success(), "serve status failed: {status_out}");
    assert!(
        status_out.contains("daemon running"),
        "status: {status_out}"
    );
    assert!(
        status_started.elapsed() < Duration::from_secs(2),
        "serve status blocked: {:?}",
        status_started.elapsed()
    );
    let probe_started = Instant::now();
    let mut sock = UnixStream::connect(tree.cfg().join("daemon.sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    sock.set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    sock.write_all(b"not-json\n").unwrap();
    let mut reply = String::new();
    BufReader::new(sock).read_line(&mut reply).unwrap();
    assert!(reply.contains("invalid request"), "socket reply: {reply:?}");
    assert!(
        probe_started.elapsed() < Duration::from_secs(2),
        "socket probe blocked: {:?}",
        probe_started.elapsed()
    );
    let started = Instant::now();
    let b = base_cmd(&tree, &["-p", "session-b"]).output().unwrap();
    let elapsed = started.elapsed();
    let b_out = String::from_utf8_lossy(&b.stdout);
    assert!(
        b.status.success(),
        "B failed: {b_out} / {}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert!(b_out.contains("fast-b"), "B output: {b_out}");
    assert!(
        elapsed < Duration::from_secs(2),
        "B blocked behind A's bash: {elapsed:?}"
    );
    let a_out = a.wait_with_output().unwrap();
    let a_text = String::from_utf8_lossy(&a_out.stdout);
    assert!(
        a_out.status.success(),
        "A failed: {a_text} / {}",
        String::from_utf8_lossy(&a_out.stderr)
    );
    assert!(a_text.contains("done-a"), "A output: {a_text}");
}
