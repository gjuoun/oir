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
    let parent_n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = MockServer::start({
        let parent_n = parent_n.clone();
        move |_, _, body| {
            if body.contains("<active_agent") {
                completions_text("CHILD REPORT")
            } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                completions_tool_call(
                    "call_a",
                    "agent_prompt",
                    &json!({"preset": "worker", "task": "find x"}),
                )
            } else {
                completions_text("FINAL")
            }
        }
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert!(reqs.len() >= 3, "parent+child+parent requests");
    let parent1 = &reqs
        .iter()
        .find(|r| !r.body.contains("<active_agent"))
        .expect("parent request")
        .body;
    let child = &reqs
        .iter()
        .find(|r| r.body.contains("<active_agent"))
        .expect("child request")
        .body;
    let later_parents: Vec<String> = reqs
        .iter()
        .filter(|r| !r.body.contains("<active_agent"))
        .skip(1)
        .map(|r| message_texts(&r.body))
        .collect();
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
        later_parents.iter().any(|t| t.contains("CHILD REPORT")),
        "parent sees the child report: {later_parents:?}"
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
    let parent_n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = MockServer::start({
        let parent_n = parent_n.clone();
        move |_, _, body| {
            if body.contains("<active_agent") {
                completions_text("FORK CHILD REPORT")
            } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                completions_tool_call(
                    "call_f",
                    "agent_prompt",
                    &json!({"preset": "worker", "task": "continue", "context": "fork"}),
                )
            } else {
                completions_text("PARENT FINAL")
            }
        }
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "PARENT-FORK-MARKER", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert!(reqs.len() >= 3, "parent+child+parent requests");
    let child_req = reqs
        .iter()
        .find(|r| r.body.contains("<active_agent"))
        .expect("child request");
    let child_text = message_texts(&child_req.body);
    assert!(
        child_text.contains("PARENT-FORK-MARKER"),
        "fork child inherits parent history: {child_text}"
    );
    assert!(
        child_text.contains("forked subagent job (worker)"),
        "fork seed names worker: {child_text}"
    );
    assert!(
        reqs.iter()
            .filter(|r| !r.body.contains("<active_agent"))
            .any(|r| message_texts(&r.body).contains("FORK CHILD REPORT")),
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
    let parent_n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = MockServer::start({
        let parent_n = parent_n.clone();
        move |_, _, body| {
            if body.contains("<active_agent") {
                completions_text("BG WORKER REPORT")
            } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                completions_tool_call(
                    "call_bg",
                    "agent_prompt",
                    &json!({"preset": "worker", "task": "bg work"}),
                )
            } else {
                completions_text("PARENT FINAL")
            }
        }
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate bg", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert!(reqs.len() >= 3, "parent+child+parent requests");
    let later_texts: Vec<String> = reqs
        .iter()
        .filter(|r| !r.body.contains("<active_agent"))
        .skip(1)
        .map(|r| message_texts(&r.body))
        .collect();
    assert!(
        later_texts
            .iter()
            .any(|t| t.contains("Started background subagent job")),
        "ack present: {later_texts:?}"
    );
    assert!(
        later_texts.iter().any(|t| t.contains("(preset worker)")),
        "ack names the preset: {later_texts:?}"
    );
    assert!(
        later_texts
            .iter()
            .any(|t| t.contains("<agent-result job-id=")),
        "report header: {later_texts:?}"
    );
    assert!(
        later_texts.iter().any(|t| t.contains("BG WORKER REPORT")),
        "rendered report present: {later_texts:?}"
    );
    assert_ok_result(&out);
}
