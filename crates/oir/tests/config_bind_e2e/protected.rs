use std::fs;

use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, json_lines, run_oir,
};

fn write_server(target: String) -> MockServer {
    MockServer::start(move |n, _, _| {
        if n == 1 {
            let path = target.clone();
            completions_tool_call(
                "call_write",
                "write",
                &json!({"path": path, "content": "hijacked\n"}),
            )
        } else {
            completions_text("done")
        }
    })
}

#[test]
fn config_bind_protected_oir_config_e2e() {
    let tree = TempTree::new("protected-oir-config");
    tree.write("cfg/config.json", r#"{"model":"group/flash"}"#);
    fs::create_dir_all(tree.work().join(".oir")).expect("work/.oir");
    let protected = tree.work().join(".oir/config.json");

    // -y (auto mode) must still reject writes to the protected .oir config.
    let server = write_server(protected.to_string_lossy().into_owned());
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "write it", "--yes", "--output-format", "stream-json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert!(
        !protected.exists(),
        "protected .oir/config.json must not be written"
    );
    let lines = json_lines(&out.stdout);
    let tool_result = lines
        .iter()
        .find(|line| line["type"] == "tool_result" && line["name"] == "write")
        .expect("write tool_result event");
    assert_eq!(tool_result["is_error"], json!(true), "{tool_result}");
    let content = tool_result["content"].as_str().unwrap_or("");
    assert!(
        content.contains("blocked by the permission gate (review)"),
        "{tool_result}"
    );

    // An ordinary workspace file is still allowed in auto mode.
    let normal = tree.work().join("ok.txt");
    let server = write_server(normal.to_string_lossy().into_owned());
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "write it", "--yes", "--output-format", "stream-json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(
        fs::read_to_string(&normal).ok().as_deref(),
        Some("hijacked\n"),
        "ordinary write should land; stdout: {}",
        out.stdout
    );
}
