//! Shared helpers for the binary e2e tests (session selection, session
//! control, interactive): temp trees, config writing, oir invocation and
//! a tokio mock model server.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::process::Command;
#[allow(dead_code)]
pub(crate) mod sync;

#[path = "../unit/support/mock_http.rs"]
mod mock_http;
pub(super) fn http_response(body: &str) -> Vec<u8> {
    mock_http::http_response("200 OK", "content-type: text/event-stream\r\n", body)
}
pub(super) fn sse_data(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}
pub(super) fn text_sse(text: &str) -> String {
    sse_data(&[
        serde_json::json!({"choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}
pub(super) fn tool_sse(
    id: &str,
    name: &str,
    args: &serde_json::Value,
    prompt_tokens: u32,
    completion_tokens: u32,
) -> String {
    let args = args.to_string();
    let (h1, t1) = args.split_at(args.len() / 2);
    sse_data(&[
        serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":h1}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t1}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"choices":[],"usage":{"prompt_tokens":prompt_tokens,"completion_tokens":completion_tokens}}),
    ])
}
pub(super) fn ok_reply(_body: &str) -> String {
    text_sse("ok")
}
pub(super) fn reply_for(body: &str) -> String {
    for (needle, reply) in [
        ("again", "reply-two"),
        ("queued hi", "reply-queued"),
        ("custom", "reply-custom"),
    ] {
        if body.contains(needle) {
            return text_sse(reply);
        }
    }
    text_sse("reply-one")
}
pub(super) fn agent_prompt_sse() -> String {
    tool_sse(
        "call_a",
        "agent_prompt",
        &serde_json::json!({"preset": "worker", "task": "find x"}),
        11,
        7,
    )
}
pub(super) fn delegate_reply(body: &str) -> String {
    if body.contains("<active_agent") {
        text_sse("CHILD REPORT")
    } else if body.contains("Started background subagent job") {
        text_sse("PARENT DONE")
    } else if body.contains("delegate child") {
        agent_prompt_sse()
    } else {
        text_sse("PARENT DONE")
    }
}
pub(super) fn temp_root_subs(tag: &str, subs: &[&str]) -> PathBuf {
    let __c1 = SystemTime::now().duration_since(UNIX_EPOCH);
    let nanos = __c1.unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("oir-e2e-{tag}-{}-{nanos}", std::process::id()));
    for sub in subs {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    root
}
pub(super) fn temp_root(tag: &str) -> PathBuf {
    temp_root_subs(tag, &["cfg", "work"])
}
fn write_config_inner(root: &Path, base_url: &str, with_m2: bool) {
    let mut models = serde_json::json!({"m": {"provider": "p"}});
    if with_m2 {
        models["m2"] = serde_json::json!({"provider": "p", "reasoning": true});
    }
    let body = serde_json::json!({"model": "m", "providers": {"p": {"api": "openai-compatible",
    "base_url": base_url, "api_key": "k"}}, "models": models,});
    std::fs::write(root.join("cfg").join("config.json"), body.to_string()).unwrap();
}
pub(super) fn write_config(root: &Path, base_url: &str) {
    write_config_inner(root, base_url, false);
}
pub(super) fn write_config_m2(root: &Path, base_url: &str) {
    write_config_inner(root, base_url, true);
}
pub(super) fn command(root: &Path, work: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oir"));
    cmd.args(args)
        .current_dir(root.join(work))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
        .stdin(std::process::Stdio::null());
    cmd
}
pub(super) async fn run_oir_w(root: &Path, work: &str, args: &[&str]) -> std::process::Output {
    command(root, work, args).output().await.expect("run oir")
}
pub(super) async fn run_oir(root: &Path, args: &[&str]) -> std::process::Output {
    run_oir_w(root, "work", args).await
}
/// stdout+stderr of an invocation.
pub(super) fn combined(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}
/// Run oir and assert success.
pub(super) async fn run_ok(root: &Path, args: &[&str]) -> std::process::Output {
    let out = run_oir(root, args).await;
    assert!(out.status.success(), "{out:?}");
    out
}
/// Run oir, assert success, and parse the last JSON result line.
pub(super) async fn run_result(root: &Path, args: &[&str]) -> serde_json::Value {
    result_json(&run_ok(root, args).await)
}
/// Write the standard worker preset under work/.oir/agents/.
pub(super) fn write_worker(root: &Path) {
    let dir = root.join("work/.oir/agents");
    std::fs::create_dir_all(&dir).expect("agents dir");
    std::fs::write(
        dir.join("worker.md"),
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    )
    .expect("worker template");
}
pub(super) async fn wait_for_bodies(bodies: &Arc<Mutex<Vec<String>>>, n: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while bodies.lock().unwrap().len() < n {
        let __a = tokio::time::Instant::now() < deadline;
        assert!(__a, "timed out waiting for {n} model calls");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
pub(super) async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    mock_http::read_request(stream).await
}
pub(super) async fn start_mock(
    reply: fn(&str) -> String,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    start_mock_inner(reply, None).await
}
/// Mock that holds (never replies in time) requests matching `hold`.
pub(super) async fn start_mock_hold(
    reply: fn(&str) -> String,
    hold: fn(&str) -> bool,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    start_mock_inner(reply, Some(hold)).await
}
async fn start_mock_inner(
    reply: fn(&str) -> String,
    hold: Option<fn(&str) -> bool>,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_request(&mut sock).await;
                seen.lock().unwrap().push(body.clone());
                if hold.is_some_and(|h| h(&body)) {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return;
                }
                let response = http_response(&reply(&body));
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), bodies, task)
}
pub(super) async fn stop_daemon(root: &Path) {
    let _ = run_oir(root, &["serve", "stop"]).await;
    let _ = std::fs::remove_file(oir::client::daemon::paths::socket_path(&root.join("cfg")));
}
pub(super) async fn finish(root: &Path) {
    stop_daemon(root).await;
    let _ = std::fs::remove_dir_all(root);
}
pub(super) fn result_json(out: &std::process::Output) -> serde_json::Value {
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    let __c1 = text.lines().rfind(|l| !l.trim().is_empty());
    let line = __c1.expect("result line");
    serde_json::from_str(line).expect("result json")
}
pub(super) async fn sess(root: &Path, work: &str, args: &[&str]) -> String {
    session_id(&run_oir_w(root, work, args).await)
}
/// sess with -p <flag> <text> --output-format json.
pub(super) async fn sess_flag(root: &Path, work: &str, flag: &str, text: &str) -> String {
    sess(root, work, &["-p", flag, text, "--output-format", "json"]).await
}
pub(super) fn session_id(out: &std::process::Output) -> String {
    result_json(out)["session_id"].as_str().unwrap().to_owned()
}
