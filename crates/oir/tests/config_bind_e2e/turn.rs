use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, last_json_line, run_oir,
};

#[test]
fn config_bind_turn_e2e_max_tokens() {
    let tree = TempTree::new("turn-limits");
    tree.write("work/hello.txt", "hi\n");
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","max_tokens":1234}"#,
    );
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call("call_1", "read", &json!({"path": "hello.txt"})),
        _ => completions_text("done"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(server.request_count(), 2, "tool call then the final answer");
    let body = server.last_body().expect("request body");
    let sent: serde_json::Value = serde_json::from_str(&body).expect("request json");
    assert_eq!(sent["max_tokens"], json!(1234), "body: {body}");
    let result = last_json_line(&out.stdout);
    assert_eq!(result["stop_reason"], json!("end_turn"), "{result}");
    assert_eq!(result["steps"], json!(2), "{result}");

    // Unset max_tokens falls back to the model's maxTokens (default 16384).
    tree.write("cfg/config.json", r#"{"model":"group/flash"}"#);
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call("call_2", "read", &json!({"path": "hello.txt"})),
        _ => completions_text("done"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(server.request_count(), 2);
    let body = server.last_body().expect("request body");
    let sent: serde_json::Value = serde_json::from_str(&body).expect("request json");
    assert_eq!(sent["max_tokens"], json!(16384), "body: {body}");
}

#[test]
fn config_bind_turn_e2e_report_path_file() {
    let tree = TempTree::new("turn-report-path");
    let server = MockServer::start(|_, _, _| completions_text("FINAL REPORT BODY"));
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let result = last_json_line(&out.stdout);
    assert_eq!(result["result"], json!("FINAL REPORT BODY"), "{result}");
    let path = result["report_path"].as_str().unwrap_or_default();
    assert!(
        path.contains("/oir/agent-") && path.ends_with("-report.md"),
        "{result}"
    );
    assert_eq!(
        std::fs::read_to_string(path).expect("report file"),
        "FINAL REPORT BODY"
    );
    let _ = std::fs::remove_file(path);

    // Plain-text output is unchanged by report writing.
    let server = MockServer::start(|_, _, _| completions_text("PLAIN BODY"));
    let out = run_oir(&tree, &tree.work(), &server, &["-p", "hi"]);
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "PLAIN BODY\n", "plain text output unchanged");
}
