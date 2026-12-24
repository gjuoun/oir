use serde_json::json;

use super::mock::{MockServer, TempTree, completions_tool_call, last_json_line, run_oir};

#[test]
fn config_bind_turn_e2e_max_steps_max_tokens() {
    let tree = TempTree::new("turn-limits");
    tree.write("work/hello.txt", "hi\n");
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","max_steps":1,"max_tokens":1234}"#,
    );
    let server = MockServer::start(|_, _, _| {
        completions_tool_call("call_1", "read", &json!({"path": "hello.txt"}))
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(
        server.request_count(),
        1,
        "max_steps=1 must stop after one request"
    );
    let body = server.last_body().expect("request body");
    let sent: serde_json::Value = serde_json::from_str(&body).expect("request json");
    assert_eq!(sent["max_tokens"], json!(1234), "body: {body}");
    let result = last_json_line(&out.stdout);
    assert_eq!(result["stop_reason"], json!("max_steps"), "{result}");
    assert_eq!(result["steps"], json!(1), "{result}");

    // Unset max_tokens falls back to the model's maxTokens (default 16384).
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","max_steps":1}"#,
    );
    let server = MockServer::start(|_, _, _| {
        completions_tool_call("call_2", "read", &json!({"path": "hello.txt"}))
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(server.request_count(), 1);
    let body = server.last_body().expect("request body");
    let sent: serde_json::Value = serde_json::from_str(&body).expect("request json");
    assert_eq!(sent["max_tokens"], json!(16384), "body: {body}");
}
