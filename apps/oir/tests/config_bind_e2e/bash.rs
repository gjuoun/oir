use super::mock::{
    MockServer, TempTree, assert_contains_all, assert_ok, completions_text, completions_tool_call,
    job_id_of, json_lines, last_tool_content, run_here, tool_result_line,
};
use serde_json::json;
use std::time::{Duration, Instant};
fn run_stream(tree: &TempTree, server: &MockServer) -> (super::mock::RunOutcome, Duration) {
    let started = Instant::now();
    let __a0 = &["-p", "run it", "--output-format", "stream-json"];
    let out = run_here(tree, server, __a0);
    let elapsed = started.elapsed();
    assert_ok(&out);
    (out, elapsed)
}
fn assert_job_started(content: &str) {
    assert!(content.starts_with("[job "), "{content}");
    assert!(content.contains(" pid "), "{content}");
}
#[test]
fn config_bind_bash_timeout_e2e() {
    let tree = TempTree::new("bash-timeout");
    tree.write("cfg/config.json", r#"{"model":"group/flash"}"#);
    let server = MockServer::start(|n, _, _| {
        if n == 1 {
            completions_tool_call(
                "call_bash",
                "bash",
                &json!({"command": "printf started; sleep 31; printf done", "timeout_ms": 60000}),
            )
        } else {
            completions_text("done")
        }
    });
    let (out, elapsed) = run_stream(&tree, &server);
    let tool_result = tool_result_line(&json_lines(&out.stdout), "bash", false);
    assert_eq!(tool_result["is_error"], json!(false), "{tool_result}");
    let content = tool_result["content"].as_str().unwrap_or("");
    assert_job_started(content);
    assert_contains_all(
        content,
        &[
            "Still running after 30000 ms — moved to background",
            "DO NOT POLL",
        ],
    );
    let requests = server.requests();
    assert!(
        requests
            .iter()
            .any(|r| r.body.contains(r#"<bash-result job-id=\"j"#)),
        "bash-result after the job finished: {} requests",
        requests.len()
    );
    let __a = elapsed >= Duration::from_secs(29) && elapsed < Duration::from_secs(45);
    assert!(__a, "bash did not really wait the fixed 30 s: {elapsed:?}");
}
#[test]
fn config_bind_bash_background_wake_e2e() {
    let tree = TempTree::new("bash-bg-wake");
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_bash",
            "bash",
            &json!({"command": "sleep 0.4; printf done", "background": true}),
        ),
        2 => completions_text("waiting"),
        _ => completions_text("all done"),
    });
    let (out, elapsed) = run_stream(&tree, &server);
    let requests = server.requests();
    assert_eq!(requests.len(), 3, "3 model requests: {}", requests.len());
    let third = &requests[2].body;
    let __a = third.contains(r#"<bash-result job-id=\"j"#) && third.contains("completed (exit 0)");
    assert!(__a, "third request carries the bash-result: {third}");
    let __a = elapsed < Duration::from_secs(10);
    assert!(__a, "background wake took too long: {elapsed:?}");
    let lines = json_lines(&out.stdout);
    assert!(
        !lines.iter().any(|line| {
            line["type"] == "tool_result"
                && (line["name"] == "job_list"
                    || line["name"] == "job_status"
                    || line["name"] == "job_kill")
        }),
        "model did not poll background job: {}",
        out.stdout
    );
    // Long background task scenario:
    let tree = TempTree::new("bash-bg-long");
    let server = MockServer::start(|n, _, body| match n {
        1 => completions_tool_call(
            "call_bash",
            "bash",
            &json!({"command": "printf started; sleep 31; printf done", "background": true}),
        ),
        2 => {
            let id = job_id_of(&last_tool_content(body));
            completions_tool_call("call_status", "job_status", &json!({"job_id": id}))
        }
        3 => {
            let id = job_id_of(&last_tool_content(body));
            completions_tool_call("call_kill", "job_kill", &json!({"job_id": id}))
        }
        _ => completions_text("done"),
    });
    let (out, elapsed) = run_stream(&tree, &server);
    // The background command sleeps 31 s: finishing well under that proves
    // the long task did not block the turn (15 s leaves room under load).
    let __a = elapsed < Duration::from_secs(15);
    assert!(__a, "background long task blocked run_oir: {elapsed:?}");
    let lines = json_lines(&out.stdout);
    let bash_result = tool_result_line(&lines, "bash", false);
    assert_eq!(bash_result["is_error"], json!(false), "{bash_result}");
    let bash_content = bash_result["content"].as_str().unwrap_or("");
    assert_job_started(bash_content);
    let id = job_id_of(bash_content);
    let status_result = tool_result_line(&lines, "job_status", false);
    assert_eq!(status_result["is_error"], json!(false), "{status_result}");
    let status_content = status_result["content"].as_str().unwrap_or("").to_owned();
    assert_contains_all(&status_content, &["running", "started"]);
    let kill_result = tool_result_line(&lines, "job_kill", false);
    assert_eq!(kill_result["is_error"], json!(false), "{kill_result}");
    assert_eq!(
        kill_result["content"].as_str().unwrap_or(""),
        format!("[job {id} killed]"),
        "{kill_result}"
    );
}
