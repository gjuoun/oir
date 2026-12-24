use std::time::{Duration, Instant};

use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, json_lines, run_oir,
};

#[test]
fn config_bind_bash_timeout_e2e() {
    let tree = TempTree::new("bash-timeout");
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","bash_timeout_ms":200}"#,
    );
    let server = MockServer::start(|n, _, _| {
        if n == 1 {
            completions_tool_call("call_bash", "bash", &json!({"command": "sleep 5"}))
        } else {
            completions_text("done")
        }
    });
    let started = Instant::now();
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "run it", "--yolo", "--output-format", "stream-json"],
    );
    let elapsed = started.elapsed();
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let lines = json_lines(&out.stdout);
    let tool_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "bash")
        .expect("bash tool_result event");
    assert_eq!(tool_result["is_error"], json!(true), "{tool_result}");
    assert!(
        tool_result["content"]
            .as_str()
            .unwrap_or("")
            .contains("timed out after 200 ms; process group killed"),
        "{tool_result}"
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "bash timeout did not kill the sleep: {elapsed:?}"
    );
}
