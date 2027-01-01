use super::*;
use serde_json::json;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(crate) type MockServer = (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>);

pub(crate) fn start_mock_async<F>(handler: F) -> MockServer
where
    F: Fn(String) -> Pin<Box<dyn Future<Output = Vec<u8>> + Send>> + Send + Sync + 'static,
{
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let handler = Arc::new(handler);
    let (base, listener) = mock_http::bind();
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
    (base, bodies, task)
}

pub(crate) fn sse(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub(crate) fn tool_sse(id: &str, name: &str, args: &str, finish: &str) -> String {
    let (head, tail) = args.split_at(args.len() / 2);
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":finish}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}

pub(crate) fn tool_call_sse(id: &str, name: &str, args: &str) -> String {
    tool_sse(id, name, args, "tool_calls")
}

pub(crate) fn cutoff_tool_call_sse(id: &str, name: &str, args: &str) -> String {
    tool_sse(id, name, args, "length")
}

pub(crate) fn text_sse_finish(text: &str, finish: &str) -> String {
    sse(&[
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[{"delta":{},"finish_reason":finish}],"usage":null}),
        json!({"id":"chatcmpl-turn","model":"group/flash","choices":[],"usage":{"prompt_tokens":13,"completion_tokens":5}}),
    ])
}

pub(crate) fn text_sse(text: &str) -> String {
    text_sse_finish(text, "stop")
}

pub(crate) fn cutoff_sse(text: &str) -> String {
    text_sse_finish(text, "length")
}

pub(crate) fn session_ctx(fx: &Fixture) -> ToolCtx {
    ToolCtx {
        cwd: fx.dir.clone(),
        session: Some(fx.sid.clone()),
        ..ToolCtx::default()
    }
}

pub(crate) fn tc(id: &str, name: &str, args: &str) -> Vec<u8> {
    sse_resp(&tool_call_sse(id, name, args))
}

pub(crate) fn tr(text: &str) -> Vec<u8> {
    sse_resp(&text_sse(text))
}

pub(crate) fn text_mock(text: &str) -> MockServer {
    sse_mock(vec![text_sse(text)])
}

pub(crate) fn fixed_mock(resp: Vec<u8>) -> MockServer {
    start_mock_async(move |_body: String| {
        let resp = resp.clone();
        Box::pin(async move { resp })
    })
}

pub(crate) fn counted_mock(responses: Vec<Vec<u8>>) -> MockServer {
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    start_mock_async(move |_body: String| {
        let n = n.clone();
        let responses = responses.clone();
        Box::pin(async move {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            responses[i.min(responses.len() - 1)].clone()
        })
    })
}

pub(crate) fn request_json(request: &str) -> serde_json::Value {
    let __c1 = request.split("\r\n\r\n").nth(1);
    let body = __c1.unwrap_or(request).trim_start();
    serde_json::from_str(body).expect("request json")
}

pub(crate) fn system_text(body: &serde_json::Value) -> String {
    body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| matches!(m["role"].as_str(), Some("system" | "developer")))
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .expect("system message")
}

pub(crate) fn system_of(request: &str) -> String {
    system_text(&request_json(request))
}

pub(crate) fn declared_tool_names(body: &serde_json::Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["function"]["name"].as_str())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn assert_stop(outcome: &TurnOutcome, reason: &str) {
    assert_eq!(outcome.stop_reason.as_deref(), Some(reason), "{outcome:?}");
}

pub(crate) async fn run_turn_seq_limits(
    fx: &mut Fixture,
    responses: Vec<Vec<u8>>,
    prompt: &str,
) -> (Arc<Mutex<Vec<String>>>, TurnOutcome, Duration) {
    let (base, bodies, server) = seq_mock(responses);
    let cancel = CancellationToken::new();
    let ctx = session_ctx(fx);
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some(prompt),
                &params(),
                &ctx,
                &opts_for(&base),
                &cancel,
            ),
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    let elapsed = started.elapsed();
    server.abort();
    (bodies, outcome, elapsed)
}

pub(crate) async fn wait_until<F: FnMut() -> bool>(mut cond: F, msg: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if cond() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{msg}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

pub(crate) async fn take_completed_wait(sid: &str, msg: &str) -> Vec<jobs::CompletedAgent> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let taken = jobs::take_completed(sid);
        if !taken.is_empty() {
            return taken;
        }
        assert!(std::time::Instant::now() < deadline, "{msg}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

thread_local! {
    static CASE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub(crate) fn set_case(name: &str) {
    CASE.with(|c| *c.borrow_mut() = name.to_owned());
}

fn case_prefix() -> String {
    CASE.with(|c| c.borrow().clone())
}

pub(crate) fn has(hay: &str, needle: &str) {
    let c = case_prefix();
    assert!(hay.contains(needle), "{c}: missing {needle:?} in {hay}");
}

pub(crate) fn lacks(hay: &str, needle: &str) {
    let c = case_prefix();
    assert!(!hay.contains(needle), "{c}: unexpected {needle:?} in {hay}");
}

pub(crate) fn parse_json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).expect("json")
}

pub(crate) fn events_of(fx: &Fixture) -> Vec<store::Event> {
    fx.store.head_path(&fx.sid).expect("head path")
}
