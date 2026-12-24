use std::fs;

use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, json_lines, run_oir,
};

fn server_for(target: String) -> MockServer {
    MockServer::start(move |n, _, _| {
        if n == 1 {
            let path = target.clone();
            completions_tool_call(
                "call_write",
                "write",
                &json!({"path": path, "content": "from-model\n"}),
            )
        } else {
            completions_text("done")
        }
    })
}

#[test]
fn config_bind_write_roots_e2e() {
    let tree = TempTree::new("write-roots");
    let outside = tree.root().join("outside");
    fs::create_dir_all(&outside).expect("outside dir");
    let target = outside.join("allowed.txt");
    let target_s = target.to_string_lossy().into_owned();

    // With write_roots configured, the auto-mode gate allows the outside write.
    let cfg = json!({"model": "group/flash", "write_roots": [outside.to_string_lossy()]});
    tree.write("cfg/config.json", &cfg.to_string());
    let server = server_for(target_s.clone());
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "write it", "--yes", "--output-format", "stream-json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(
        fs::read_to_string(&target).ok().as_deref(),
        Some("from-model\n"),
        "outside write should land; stdout: {}",
        out.stdout
    );

    // Without write_roots the same write is blocked by the gate.
    let _ = fs::remove_file(&target);
    tree.write("cfg/config.json", r#"{"model":"group/flash"}"#);
    let server = server_for(target_s);
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "write it", "--yes", "--output-format", "stream-json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert!(!target.exists(), "write outside roots must not happen");
    let lines = json_lines(&out.stdout);
    let tool_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "write")
        .expect("write tool_result event");
    assert_eq!(tool_result["is_error"], json!(true), "{tool_result}");
    assert!(
        tool_result["content"]
            .as_str()
            .unwrap_or("")
            .contains("blocked by the permission gate"),
        "{tool_result}"
    );
}
