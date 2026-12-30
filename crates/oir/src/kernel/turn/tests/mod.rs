use super::*;
use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
use crate::kernel::llm::RetryPolicy;
use crate::kernel::mcp::McpToolDef;
use crate::kernel::store::{SessionInfo, SessionOptions};
use serde_json::json;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
mod agent_background;
mod agent_executor;
mod agent_executor_more;
mod agent_executor_wait;
mod agent_model;
mod agent_report;
mod agent_shared;
mod agent_support;
mod agent_templates;
#[path = "agent.rs"]
mod agent_tests;
mod agent_tools;
mod append_prompt;
mod background_notify;
mod background_notify_race;
mod codemode;
mod codemode_agent;
mod codemode_agent_bg;
mod codemode_agent_ctx;
mod codemode_agent_limit;
mod codemode_only;
mod codemode_timeout;
mod compact_prefix;
mod compaction;
mod events;
mod hooks;
mod hooks_e2e;
mod hooks_e2e_more;
mod hooks_stop;
mod hooks_support;
mod hub;
mod job_cascade;
mod job_tools;
mod jobs_projection;
mod loops;
#[cfg(feature = "tls")]
mod mcp;
mod media_read;
mod output_cut;
mod peer_tools;
mod perf_c1;
mod project_context;
mod retry;
mod runner_support;
mod steer;
async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await.expect("read request");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
        let content_length: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if buf.len() >= pos + 4 + content_length {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn http_response(status: &str, extra: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn start_mock<F>(handler: F) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>)
where
    F: Fn(usize) -> Vec<u8> + Send + Sync + 'static,
{
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let handler = Arc::new(handler);
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind std");
    let addr = std_listener.local_addr().expect("addr");
    std_listener.set_nonblocking(true).expect("nonblocking");
    let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
    let task = tokio::spawn(async move {
        let mut n = 0usize;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            n += 1;
            let body = read_request(&mut sock).await;
            seen.lock().expect("bodies lock").push(body);
            let response = handler(n);
            let _ = sock.write_all(&response).await;
            let _ = sock.flush().await;
        }
    });
    (format!("http://{addr}/v1"), bodies, task)
}

/// Concurrent mock HTTP: one task per connection, the handler receives the
/// full request body and returns the response bytes asynchronously.
fn start_mock_async<F>(handler: F) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>)
where
    F: Fn(String) -> Pin<Box<dyn Future<Output = Vec<u8>> + Send>> + Send + Sync + 'static,
{
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let handler = Arc::new(handler);
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind std");
    let addr = std_listener.local_addr().expect("addr");
    std_listener.set_nonblocking(true).expect("nonblocking");
    let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let handler = handler.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_request(&mut sock).await;
                seen.lock().expect("bodies").push(body.clone());
                let response = handler(body).await;
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), bodies, task)
}

fn sse(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

fn tool_call_sse(id: &str, name: &str, args: &str) -> String {
    let (head, tail) = args.split_at(args.len() / 2);
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}

fn text_sse(text: &str) -> String {
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":13,"completion_tokens":5}}),
    ])
}

fn cutoff_sse(text: &str) -> String {
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"length"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":13,"completion_tokens":5}}),
    ])
}

fn cutoff_tool_call_sse(id: &str, name: &str, args: &str) -> String {
    let (head, tail) = args.split_at(args.len() / 2);
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":"length"}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-turn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct Fixture {
    dir: PathBuf,
    store: Store,
    sid: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(tag: &str) -> Fixture {
    let dir = temp_dir(tag);
    let mut store = Store::open(dir.join("oir.db")).expect("open store");
    let sid = store
        .create_session(&dir.to_string_lossy(), SessionOptions::default())
        .expect("create session");
    Fixture { dir, store, sid }
}

fn opts_for(base: String) -> StreamOptions {
    StreamOptions {
        spec: Some(ModelSpec {
            id: "group/flash".to_owned(),
            wire: WireApi::Completions,
            base_url: base,
            credential: Credential::ApiKey("acme".to_owned()),
            caps: ModelCaps::default(),
        }),
        api_key: Some("test-key".to_owned()),
        policy: Some(RetryPolicy {
            max_attempts: 8,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::ZERO,
        }),
        ..StreamOptions::default()
    }
}

fn params() -> TurnParams {
    TurnParams {
        model: "group/flash".to_owned(),
        media_read: std::collections::BTreeMap::new(),
        max_tokens: 1024,
        context_window: 0,
        hooks: Arc::new(Vec::new()),
        system_prompt: None,
        append_system_prompt: None,
        system_prebuilt: None,
        steer: SteerQueue::default(),
        model_resolver: None,
        session_run: None,
    }
}

fn kinds(store: &Store, sid: &str) -> Vec<String> {
    store
        .head_path(sid)
        .expect("head path")
        .iter()
        .map(|e| e.kind.clone())
        .collect()
}

/// codemode tool_call SSE response invoking `script`.
fn codemode_sse(id: &str, script: &str) -> Vec<u8> {
    let args = serde_json::to_string(&json!({ "code": script })).unwrap();
    let body = tool_call_sse(id, "codemode", &args);
    http_response("200 OK", "content-type: text/event-stream\r\n", &body)
}

/// Sub-agent sessions whose parent is `parent` (list_sessions omits them).
fn child_sessions(store: &Store, parent: &str) -> Vec<SessionInfo> {
    let ids: Vec<String> = {
        let conn = store.lock_conn();
        let mut stmt = conn
            .prepare("SELECT id FROM sessions WHERE parent_session = ?1 ORDER BY rowid")
            .expect("prepare");
        let rows = stmt
            .query_map([parent], |row| row.get::<_, String>(0))
            .expect("query");
        rows.filter_map(std::result::Result::ok).collect()
    };
    ids.iter()
        .filter_map(|id| store.get_session(id).ok().flatten())
        .collect()
}

fn tool_ctx(dir: &Path) -> ToolCtx {
    ToolCtx {
        cwd: dir.to_path_buf(),
        data_dir: None,
        session: None,
        bash_timeout_ms: None,
    }
}
