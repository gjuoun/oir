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
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_a",
            "agent_prompt",
            &json!({"preset": "worker", "task": "find x"}),
        ),
        2 => completions_text("CHILD REPORT"),
        _ => completions_text("FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let (parent1, child, parent2) = (&reqs[0].body, &reqs[1].body, &reqs[2].body);
    let parent_system = system_text(parent1);
    let child_system = system_text(child);
    assert!(parent_system.contains("<codemode>"), "{parent_system}");
    assert!(
        parent_system
            .contains("  agent_prompt — Delegate a self-contained task to a subagent job."),
        "parent section advertises agent_prompt: {parent_system}"
    );
    assert!(child_system.contains("<codemode>"), "{child_system}");
    assert!(
        !child_system.contains("  agent_prompt —")
            && !child_system.contains("  agent_steer —")
            && !child_system.contains("  agent_kill —"),
        "child section omits agent tools: {child_system}"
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
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_f",
            "agent_prompt",
            &json!({"preset": "worker", "task": "continue", "context": "fork"}),
        ),
        2 => completions_text("FORK CHILD REPORT"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "PARENT-FORK-MARKER", "--output-format", "json"],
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
        child_text.contains("forked subagent job (worker)"),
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
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_bg",
            "agent_prompt",
            &json!({"preset": "worker", "task": "bg work"}),
        ),
        2 => completions_text("BG WORKER REPORT"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate bg", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let parent2 = message_texts(&reqs[2].body);
    assert!(
        parent2.contains("Started background subagent job"),
        "ack present: {parent2}"
    );
    assert!(
        parent2.contains("(preset worker)"),
        "ack names the preset: {parent2}"
    );
    assert!(
        parent2.contains("[subagent job worker"),
        "report header: {parent2}"
    );
    assert!(
        parent2.contains("BG WORKER REPORT"),
        "rendered report present: {parent2}"
    );
    assert_ok_result(&out);
}
