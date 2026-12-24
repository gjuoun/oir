//! Shared fixtures for the config-bind e2e: a temp config/work tree, a
//! scripted mock HTTP/SSE server that records every request, and binary
//! spawn/parse helpers.

#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct TempTree {
    root: PathBuf,
}

impl TempTree {
    pub fn new(test: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("oir-config-bind-{}-{test}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg")).expect("cfg dir");
        fs::create_dir_all(root.join("work")).expect("work dir");
        fs::write(
            root.join("cfg/secrets.json"),
            "{\"magpie\":\"test-key\",\"anthropic\":\"test-key\",\"openai\":\"test-key\"}\n",
        )
        .expect("secrets fixture");
        Self { root }
    }

    pub fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, content).expect("write fixture");
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cfg(&self) -> PathBuf {
        self.root.join("cfg")
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[derive(Debug, Clone)]
pub struct Captured {
    pub path: String,
    pub body: String,
}

type Handler = Box<dyn Fn(usize, &str, &str) -> String + Send + Sync>;

pub struct MockServer {
    port: u16,
    captured: Arc<Mutex<Vec<Captured>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    pub fn start(handler: impl Fn(usize, &str, &str) -> String + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_captured = captured.clone();
        let thread_stop = stop.clone();
        let handler: Handler = Box::new(handler);
        let handle = std::thread::spawn(move || {
            let mut n = 0usize;
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        n += 1;
                        handle_conn(stream, n, &thread_captured, &handler);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            captured,
            stop,
            handle: Some(handle),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn requests(&self) -> Vec<Captured> {
        self.captured.lock().expect("captured").clone()
    }

    pub fn request_count(&self) -> usize {
        self.captured.lock().expect("captured").len()
    }

    pub fn last_body(&self) -> Option<String> {
        self.captured
            .lock()
            .expect("captured")
            .last()
            .map(|c| c.body.clone())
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

fn handle_conn(
    mut stream: TcpStream,
    n: usize,
    captured: &Arc<Mutex<Vec<Captured>>>,
    handler: &Handler,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    let mut path = String::new();
    let mut content_length: usize = 0;
    let mut first = true;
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
        if first {
            path = trimmed.split_whitespace().nth(1).unwrap_or("").to_owned();
            first = false;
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
    let body_s = String::from_utf8_lossy(&body).into_owned();
    captured.lock().expect("captured").push(Captured {
        path: path.clone(),
        body: body_s.clone(),
    });
    let payload = handler(n, &path, &body_s);
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

pub struct RunOutcome {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

pub fn run_oir(tree: &TempTree, work: &Path, server: &MockServer, args: &[&str]) -> RunOutcome {
    let output = Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(work)
        .env("OIR_CONFIG_DIR", tree.cfg())
        .env("OIR_BASE_URL", server.base_url())
        .env("XDG_CONFIG_HOME", tree.root().join("xdg"))
        .env("XDG_DATA_HOME", tree.root().join("data"))
        .stdin(Stdio::null())
        .output()
        .expect("spawn oir");
    RunOutcome {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

pub fn json_lines(stdout: &str) -> Vec<serde_json::Value> {
    stdout
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('{') {
                serde_json::from_str(trimmed).ok()
            } else {
                None
            }
        })
        .collect()
}

pub fn last_json_line(stdout: &str) -> serde_json::Value {
    json_lines(stdout).pop().expect("a JSON line on stdout")
}

fn sse_data(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str("data: ");
        out.push_str(&chunk.to_string());
        out.push_str("\n\n");
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub fn completions_text(text: &str) -> String {
    sse_data(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

pub fn completions_tool_call(id: &str, name: &str, args: &serde_json::Value) -> String {
    let args_s = args.to_string();
    let (head, tail) = args_s.split_at(args_s.len() / 2);
    sse_data(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

pub fn responses_text(text: &str) -> String {
    format!(
        "event: response.created\ndata: {{\"type\":\"response.created\",\"response\":{{\"id\":\"r1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}}}\n\nevent: response.output_item.added\ndata: {{\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{{\"type\":\"message\",\"id\":\"m1\"}}}}\n\nevent: response.output_text.delta\ndata: {{\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"{text}\"}}\n\nevent: response.completed\ndata: {{\"type\":\"response.completed\",\"response\":{{\"id\":\"r1\",\"model\":\"gpt-5\",\"status\":\"completed\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":2}}}}}}\n\n"
    )
}

pub fn anthropic_text(text: &str) -> String {
    format!(
        "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":1}}}}}}\n\nevent: content_block_start\ndata: {{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{{\"type\":\"text\",\"text\":\"\"}}}}\n\nevent: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":\"{text}\"}}}}\n\nevent: content_block_stop\ndata: {{\"type\":\"content_block_stop\",\"index\":0}}\n\nevent: message_delta\ndata: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"end_turn\"}},\"usage\":{{\"output_tokens\":2}}}}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
    )
}
