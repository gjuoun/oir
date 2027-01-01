use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, last_json_line, run_here,
    run_oir,
};
use serde_json::json;
fn read_tool_server(call_id: &str) -> MockServer {
    let call_id = call_id.to_owned();
    MockServer::start(move |n, _, _| {
        if n == 1 {
            completions_tool_call(&call_id, "read", &json!({"path": "hello.txt"}))
        } else {
            completions_text("done")
        }
    })
}
#[test]
fn config_bind_turn_e2e_max_tokens() {
    let tree = TempTree::new("turn-limits");
    tree.write("work/hello.txt", "hi\n");
    // (case, config, expected max_tokens, check result lines)
    for (name, cfg, expected, check_result) in [
        (
            "configured",
            r#"{"model":"group/flash","max_tokens":1234}"#,
            1234,
            true,
        ),
        (
            "default-fallback",
            r#"{"model":"group/flash"}"#,
            16384,
            false,
        ),
    ] {
        tree.write("cfg/config.json", cfg);
        let server = read_tool_server("call_1");
        let out = run_here(&tree, &server, &["-p", "hi", "--output-format", "json"]);
        let __a = out.success;
        assert!(__a, "{name}: stdout: {} stderr: {}", out.stdout, out.stderr);
        let __a = server.request_count();
        assert_eq!(__a, 2, "{name}: tool call then the final answer");
        let body = server.last_body().expect("request body");
        let sent: serde_json::Value = serde_json::from_str(&body).expect("request json");
        assert_eq!(sent["max_tokens"], json!(expected), "{name}: body: {body}");
        if check_result {
            let result = last_json_line(&out.stdout);
            assert_eq!(result["stop_reason"], json!("end_turn"), "{result}");
            assert_eq!(result["steps"], json!(2), "{result}");
        }
    }
    // Report path file (second scenario):
    let tree = TempTree::new("turn-report-path");
    let server = MockServer::start(|_, _, _| completions_text("FINAL REPORT BODY"));
    let out = run_here(&tree, &server, &["-p", "hi", "--output-format", "json"]);
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let result = last_json_line(&out.stdout);
    assert_eq!(result["result"], json!("FINAL REPORT BODY"), "{result}");
    let path = result["report_path"].as_str().unwrap_or_default();
    let __a = path.contains("/oir/agent-") && path.ends_with("-report.md");
    assert!(__a, "{result}");
    let __h1 = std::fs::read_to_string(path).expect("report file");
    assert_eq!(__h1, "FINAL REPORT BODY");
    let _ = std::fs::remove_file(path);
    // Plain-text output is unchanged by report writing.
    let server = MockServer::start(|_, _, _| completions_text("PLAIN BODY"));
    let out = run_oir(&tree, &tree.work(), &server, &["-p", "hi"]);
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "PLAIN BODY\n", "plain text output unchanged");
}
