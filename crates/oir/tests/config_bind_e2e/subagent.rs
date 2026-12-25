use std::path::Path;
use std::process::Command;

use serde_json::json;

use super::mock::{
    MockServer, TempTree, agent_parameters, completions_text, completions_tool_call,
    last_json_line, last_tool_content, message_texts, run_oir, system_text, tool_names,
};

fn assert_ok_result(out: &super::mock::RunOutcome) {
    let result = last_json_line(&out.stdout);
    assert_eq!(result["is_error"], json!(false), "{result}");
    assert_ne!(result["stop_reason"], json!("error"), "{result}");
}

fn git(args: &[&str]) -> String {
    let out = Command::new("git").args(args).output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
fn config_bind_subagent_worker_spawn_e2e() {
    let tree = TempTree::new("subagent-spawn");
    tree.write("work/hello.txt", "hi\n");
    let server = MockServer::start(|n, _, _| match n {
        1 => completions_tool_call(
            "call_a",
            "agent",
            &json!({"task": "find x", "description": "find x"}),
        ),
        2 => completions_text("CHILD REPORT"),
        _ => completions_text("FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate", "--yolo", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let (parent1, child, parent2) = (&reqs[0].body, &reqs[1].body, &reqs[2].body);
    assert_eq!(
        system_text(child),
        system_text(parent1),
        "child shares the parent's system prompt"
    );
    let child_tools = tool_names(child);
    assert!(
        !child_tools.contains(&"agent".to_owned()),
        "child tools omit agent: {child_tools:?}"
    );
    assert!(child_tools.contains(&"read".to_owned()), "{child_tools:?}");
    assert!(
        child_tools.contains(&"codemode".to_owned()),
        "{child_tools:?}"
    );
    let params = agent_parameters(parent1);
    assert!(params["properties"].get("type").is_none(), "{params}");
    assert!(params["properties"].get("task").is_some(), "{params}");
    assert!(tool_names(parent1).contains(&"agent".to_owned()));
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
            &json!({"task": "continue", "context": "fork"}),
        ),
        2 => completions_text("FORK CHILD REPORT"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &[
            "-p",
            "PARENT-FORK-MARKER",
            "--yolo",
            "--output-format",
            "json",
        ],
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
        &["-p", "delegate bg", "--yolo", "--output-format", "json"],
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

#[test]
fn config_bind_subagent_worktree_e2e() {
    let tree = TempTree::new("subagent-worktree");
    tree.write("work/hello.txt", "hi\n");
    let work = tree.work();
    let work_s = work.to_string_lossy().into_owned();
    git(&["-C", &work_s, "init", "-q"]);
    git(&["-C", &work_s, "config", "user.email", "test@example.com"]);
    git(&["-C", &work_s, "config", "user.name", "Test"]);
    git(&["-C", &work_s, "add", "-A"]);
    git(&["-C", &work_s, "commit", "-q", "-m", "init"]);
    let head_before = git(&["-C", &work_s, "rev-parse", "HEAD"]);
    let server = MockServer::start(|n, _, body| match n {
        1 => completions_tool_call(
            "call_wt",
            "agent",
            &json!({"task": "inspect worktree", "isolation": "worktree"}),
        ),
        2 => completions_tool_call(
            "call_top",
            "bash",
            &json!({"command": "git rev-parse --show-toplevel"}),
        ),
        3 => {
            let top = last_tool_content(body)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
            completions_text(&format!("WORKTREE TOP {top}"))
        }
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &work,
        &server,
        &["-p", "wt task", "--yolo", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(
        reqs.len(),
        4,
        "parent+child bash+child report+parent requests"
    );
    assert_ne!(system_text(&reqs[1].body), "");
    let report = last_tool_content(&reqs[3].body);
    assert!(report.contains("WORKTREE TOP"), "{report}");
    let top = report
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches('"');
    let canon_top =
        std::fs::canonicalize(top).unwrap_or_else(|e| panic!("worktree path {top} missing: {e}"));
    let canon_roots =
        std::fs::canonicalize(tree.cfg().join("worktrees")).expect("cfg/worktrees exists");
    assert!(
        canon_top.starts_with(&canon_roots),
        "child report path {top} must be under cfg/worktrees"
    );
    assert!(Path::new(top).exists(), "worktree is on disk: {top}");
    let list = git(&["-C", &work_s, "worktree", "list"]);
    assert!(
        list.contains("oir/s_"),
        "git worktree list shows the oir/s_ branch worktree: {list}"
    );
    assert!(
        list.contains("worktrees"),
        "git worktree list shows cfg/worktrees path: {list}"
    );
    assert_eq!(
        git(&["-C", &work_s, "status", "--porcelain"]),
        "",
        "parent workspace unchanged"
    );
    assert_eq!(git(&["-C", &work_s, "rev-parse", "HEAD"]), head_before);
    assert_eq!(
        std::fs::read_to_string(work.join("hello.txt")).unwrap(),
        "hi\n"
    );
    assert_ok_result(&out);
}

#[test]
fn config_bind_subagent_output_schema_e2e() {
    let tree = TempTree::new("subagent-schema");
    let schema = json!({
        "type": "object",
        "properties": {"ok": {"type": "boolean"}},
        "required": ["ok"],
    });
    let server = MockServer::start(move |n, _, _| match n {
        1 => completions_tool_call(
            "call_s",
            "agent",
            &json!({"task": "structured", "output_schema": schema.clone()}),
        ),
        2 => completions_text("{\"ok\":true}"),
        _ => completions_text("PARENT FINAL"),
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "json task", "--yolo", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 3, "parent+child+parent requests");
    let child_sys = system_text(&reqs[1].body);
    assert!(
        child_sys.contains("Your final message must be a single JSON value"),
        "schema instruction in child system: {child_sys}"
    );
    assert!(child_sys.contains("JSON Schema"), "{child_sys}");
    assert!(child_sys.contains("\"ok\""), "{child_sys}");
    let parent2 = message_texts(&reqs[2].body);
    assert!(
        parent2.contains("{\"ok\":true}"),
        "parent sees the JSON report: {parent2}"
    );
    assert_ok_result(&out);
}
