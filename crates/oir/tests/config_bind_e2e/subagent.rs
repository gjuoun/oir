use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, last_json_line, message_texts,
    run_oir, system_text, tool_names,
};

fn assert_ok_result(out: &super::mock::RunOutcome) {
    let result = last_json_line(&out.stdout);
    assert_eq!(result["is_error"], json!(false), "{result}");
    assert_ne!(result["stop_reason"], json!("error"), "{result}");
}

#[test]
fn config_bind_subagent_worker_spawn_e2e() {
    let tree = TempTree::new("subagent-spawn");
    tree.write("work/hello.txt", "hi\n");
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_a",
            "agent",
            &json!({"task": "find x", "description": "find x", "background": false}),
        ),
        2 => completions_text("CHILD REPORT"),
        _ => completions_text("FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["delegate", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let (parent1, child, parent2) = (&reqs[0].body, &reqs[1].body, &reqs[2].body);
    let parent_system = system_text(parent1);
    let child_system = system_text(child);
    assert!(parent_system.contains("<codemode>"), "{parent_system}");
    assert!(
        parent_system.contains("  agent: (args: {\n    task: string;"),
        "parent section advertises agent: {parent_system}"
    );
    assert!(child_system.contains("<codemode>"), "{child_system}");
    assert!(
        !child_system.contains("  agent: (args: {"),
        "child section omits agent: {child_system}"
    );
    assert_eq!(tool_names(parent1), ["codemode"]);
    assert_eq!(tool_names(child), ["codemode"]);
    assert!(
        message_texts(parent2).contains("CHILD REPORT"),
        "parent sees the child report: {}",
        message_texts(parent2)
    );
    assert_ok_result(&out);
}

#[test]
fn config_bind_subagent_fork_e2e() {
    let tree = TempTree::new("subagent-fork");
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_f",
            "agent",
            &json!({"task": "continue", "context": "fork", "background": false}),
        ),
        2 => completions_text("FORK CHILD REPORT"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["PARENT-FORK-MARKER", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let child_text = message_texts(&reqs[1].body);
    assert!(
        child_text.contains("PARENT-FORK-MARKER"),
        "fork child inherits parent history: {child_text}"
    );
    assert!(
        child_text.contains("forked sub-agent (worker)"),
        "fork seed names worker: {child_text}"
    );
    assert!(
        message_texts(&reqs[2].body).contains("FORK CHILD REPORT"),
        "parent sees fork report"
    );
    assert_ok_result(&out);
}

#[test]
fn config_bind_subagent_background_e2e() {
    let tree = TempTree::new("subagent-bg");
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_bg",
            "agent",
            &json!({"task": "bg work", "background": true, "description": "bg"}),
        ),
        2 => completions_text("BG WORKER REPORT"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["delegate bg", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let parent2 = message_texts(&reqs[2].body);
    assert!(
        parent2.contains("Started background agent"),
        "ack present: {parent2}"
    );
    assert!(parent2.contains("(worker"), "ack names worker: {parent2}");
    assert!(
        parent2.contains("[agent worker"),
        "report header: {parent2}"
    );
    assert!(
        parent2.contains("BG WORKER REPORT"),
        "rendered report present: {parent2}"
    );
    assert_ok_result(&out);
}
