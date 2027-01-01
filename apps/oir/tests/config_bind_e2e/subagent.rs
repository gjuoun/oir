use super::mock::{
    TempTree, assert_any_contains, assert_ok_result, child_request, delegate_run,
    later_parent_texts, message_texts, parent_requests, system_text, tool_names, write_worker,
};
use serde_json::json;
#[test]
fn config_bind_subagent_worker_spawn_e2e() {
    let tree = TempTree::new("subagent-spawn");
    tree.write("work/hello.txt", "hi\n");
    write_worker(&tree);
    let __a0 = &tree;
    let __a1 = "CHILD REPORT";
    let __a2 = "call_a";
    let __a3 = json!({"preset": "worker", "task": "find x"});
    let (out, reqs) = delegate_run(__a0, __a1, __a2, __a3, "FINAL", "delegate");
    let parents = parent_requests(&reqs);
    let first_parent_body = &parents.first().expect("parent request").body;
    let child = &child_request(&reqs).body;
    let parent_system = system_text(first_parent_body);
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
    assert_eq!(tool_names(first_parent_body), ["codemode"]);
    assert_eq!(tool_names(child), ["codemode"]);
    assert_any_contains(&later_parent_texts(&reqs), "CHILD REPORT");
    assert_ok_result(&out);
}
#[test]
fn config_bind_subagent_fork_e2e() {
    let tree = TempTree::new("subagent-fork");
    write_worker(&tree);
    let __a0 = &tree;
    let __a1 = "FORK CHILD REPORT";
    let __a2 = "call_f";
    let __a3 = json!({"preset": "worker", "task": "continue", "context": "fork"});
    let (out, reqs) = delegate_run(__a0, __a1, __a2, __a3, "PARENT FINAL", "PARENT-FORK-MARKER");
    let child_text = message_texts(&child_request(&reqs).body);
    let __a = child_text.contains("PARENT-FORK-MARKER");
    assert!(__a, "fork child inherits parent history: {child_text}");
    let __a = child_text.contains("forked subagent job (worker)");
    assert!(__a, "fork seed names worker: {child_text}");
    assert!(
        parent_requests(&reqs)
            .iter()
            .any(|r| message_texts(&r.body).contains("FORK CHILD REPORT")),
        "parent sees fork report"
    );
    assert_ok_result(&out);
}
#[test]
fn config_bind_subagent_background_e2e() {
    let tree = TempTree::new("subagent-bg");
    write_worker(&tree);
    let __a0 = &tree;
    let __a1 = "BG WORKER REPORT";
    let __a2 = "call_bg";
    let __a3 = json!({"preset": "worker", "task": "bg work"});
    let (out, reqs) = delegate_run(__a0, __a1, __a2, __a3, "PARENT FINAL", "delegate bg");
    let later = later_parent_texts(&reqs);
    for needle in [
        "Started background subagent job",
        "(preset worker)",
        "<agent-result job-id=",
        "BG WORKER REPORT",
    ] {
        assert_any_contains(&later, needle);
    }
    assert_ok_result(&out);
}
