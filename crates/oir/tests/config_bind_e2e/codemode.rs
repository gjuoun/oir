use super::mock::{MockServer, TempTree, completions_text, run_oir, system_text, tool_names};

#[test]
fn codemode_only_request_declares_codemode() {
    let tree = TempTree::new("codemode-default");
    tree.write("cfg/config.json", r#"{"model":"group/flash"}"#);
    tree.write("work/hello.txt", "hi\n");
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
    let server = MockServer::start(|_, _, _| completions_text("DONE"));
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(server.request_count(), 1);
    let body = server.last_body().expect("request body");
    assert_eq!(tool_names(&body), ["codemode"], "body: {body}");
    let system = system_text(&body);
    assert!(system.contains("<codemode>"), "{system}");
    assert!(
        system.contains("  read: (args: {\n    path: string;"),
        "{system}"
    );
    assert!(
        system.contains("  bash: (args: {\n    command: string;"),
        "{system}"
    );
    assert!(system.contains("  agent_prompt: (args: {"), "{system}");
}
