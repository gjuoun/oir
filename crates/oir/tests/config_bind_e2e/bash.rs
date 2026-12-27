use std::time::{Duration, Instant};

use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, json_lines, last_tool_content,
    run_oir,
};

fn job_id_of(content: &str) -> String {
    let start = content.find("[job ").expect("job handle") + 5;
    let rest = &content[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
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
    let started = Instant::now();
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "run it", "--output-format", "stream-json"],
    );
    let elapsed = started.elapsed();
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let lines = json_lines(&out.stdout);
    let tool_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "bash")
        .expect("bash tool_result event");
    assert_eq!(tool_result["is_error"], json!(false), "{tool_result}");
    let content = tool_result["content"].as_str().unwrap_or("");
    assert!(content.starts_with("[job "), "{tool_result}");
    assert!(content.contains(" pid "), "{tool_result}");
    assert!(
        content.contains("Still running after 30000 ms — moved to background"),
        "{tool_result}"
    );
    assert!(content.contains("DO NOT POLL"), "{tool_result}");
    let requests = server.requests();
    assert!(
        requests
            .iter()
            .any(|r| r.body.contains(r#"<bash-result job-id=\"j"#)),
        "bash-result after the job finished: {} requests",
        requests.len()
    );
    assert!(
        elapsed >= Duration::from_secs(29) && elapsed < Duration::from_secs(45),
        "bash did not really wait the fixed 30 s: {elapsed:?}"
    );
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
    let started = Instant::now();
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "run it", "--output-format", "stream-json"],
    );
    let elapsed = started.elapsed();
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let requests = server.requests();
    assert_eq!(requests.len(), 3, "3 model requests: {}", requests.len());
    let third = &requests[2].body;
    assert!(
        third.contains(r#"<bash-result job-id=\"j"#) && third.contains("completed (exit 0)"),
        "third request carries the bash-result: {third}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "background wake took too long: {elapsed:?}"
    );
    let lines = json_lines(&out.stdout);
    assert!(
        !lines
            .iter()
            .any(|line| line["type"] == "tool_result" && line["name"] == "process"),
        "model never called process: {}",
        out.stdout
    );
}

#[test]
fn config_bind_bash_background_long_task_e2e() {
    let tree = TempTree::new("bash-bg-long");
    let server = MockServer::start(|n, _, body| match n {
        1 => completions_tool_call(
            "call_bash",
            "bash",
            &json!({"command": "printf started; sleep 31; printf done", "background": true}),
        ),
        2 => {
            let id = job_id_of(&last_tool_content(body));
            completions_tool_call(
                "call_status",
                "process",
                &json!({"action": "status", "job_id": id}),
            )
        }
        3 => {
            let id = job_id_of(&last_tool_content(body));
            completions_tool_call(
                "call_kill",
                "process",
                &json!({"action": "kill", "job_id": id}),
            )
        }
        _ => completions_text("done"),
    });
    let started = Instant::now();
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "run it", "--output-format", "stream-json"],
    );
    let elapsed = started.elapsed();
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    // The background command sleeps 31 s: finishing well under that proves the
    // long task did not block the turn. 15 s leaves room for a loaded machine.
    assert!(
        elapsed < Duration::from_secs(15),
        "background long task blocked run_oir: {elapsed:?}"
    );
    let lines = json_lines(&out.stdout);
    let bash_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "bash")
        .expect("bash tool_result event");
    assert_eq!(bash_result["is_error"], json!(false), "{bash_result}");
    let bash_content = bash_result["content"].as_str().unwrap_or("");
    assert!(bash_content.starts_with("[job "), "{bash_result}");
    assert!(bash_content.contains(" pid "), "{bash_result}");
    let id = job_id_of(bash_content);
    let status_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "process")
        .expect("process status tool_result event");
    let status_content = status_result["content"].as_str().unwrap_or("");
    assert!(status_content.contains("running"), "{status_result}");
    assert!(status_content.contains("started"), "{status_result}");
    let kill_result = lines
        .iter()
        .rev()
        .find(|line| line["type"] == "tool_result" && line["name"] == "process")
        .expect("process kill tool_result event");
    assert_eq!(
        kill_result["content"].as_str().unwrap_or(""),
        format!("[job {id} killed]"),
        "{kill_result}"
    );
}
