//! Real-binary e2e: `oir session ...` control commands — list/show/queue/stop,
//! `-c` continue and `--session <id>`.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]
use std::time::Duration;
#[path = "e2e_support/mod.rs"]
mod support;
use support::{
    combined, delegate_reply, finish, reply_for, run_oir, run_ok, run_result, start_mock,
    start_mock_hold, temp_root, write_config, write_worker,
};
#[tokio::test]
async fn e2e_directory_session_list_show_and_session_flag() {
    let root = temp_root("basic");
    let (base, bodies, server) = start_mock(reply_for).await;
    write_config(&root, &base);
    let value = run_result(&root, &["-p", "hello", "--output-format", "json"]).await;
    assert_eq!(value["type"], "result");
    assert_eq!(value["result"], "reply-one");
    let sid = value["session_id"].as_str().unwrap().to_owned();
    assert!(sid.starts_with("s_"), "directory session id printed: {sid}");
    let listed =
        String::from_utf8_lossy(&run_ok(&root, &["session", "list"]).await.stdout).into_owned();
    assert!(listed.contains(&sid), "{listed}");
    assert!(listed.contains("idle"), "{listed}");
    let shown = String::from_utf8_lossy(&run_ok(&root, &["session", "show", &sid]).await.stdout)
        .into_owned();
    for key in ["id:", "title:", "cwd:", "events:", "state:"] {
        assert!(shown.contains(key), "missing {key} in {shown}");
    }
    for needle in ["events: 2", "state: idle", "stop_reason: end_turn"] {
        assert!(shown.contains(needle), "{shown}");
    }
    // `-c` continues the most recent session for this directory.
    let value = run_result(&root, &["-c", "-p", "again", "--output-format", "json"]).await;
    assert_eq!(value["session_id"], sid);
    assert_eq!(value["result"], "reply-two");
    // --session <id> creates a session with that id, then resumes it.
    for (input, expected) in [("custom one", "reply-custom"), ("again", "reply-two")] {
        let value = run_result(
            &root,
            &[
                "-p",
                "--session",
                "s_custom",
                input,
                "--output-format",
                "json",
            ],
        )
        .await;
        assert_eq!(value["session_id"], "s_custom");
        assert_eq!(value["result"], expected, "{input}");
    }
    assert_eq!(bodies.lock().unwrap().len(), 4);
    for args in [["session", "new"], ["session", "continue"]] {
        let out = run_oir(&root, &args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    server.abort();
    finish(&root).await;
}
#[tokio::test]
async fn e2e_queue_steer_on_idle_session_errors() {
    let root = temp_root("queue");
    let (base, bodies, server) = start_mock(reply_for).await;
    write_config(&root, &base);
    let __c1 = run_result(&root, &["-p", "hi", "--output-format", "json"]);
    let sid = __c1.await["session_id"].as_str().unwrap().to_owned();
    let bodies_before = bodies.lock().unwrap().len();
    for args in [
        vec!["session", "queue", sid.as_str(), "queued hi"],
        vec!["session", "steer", sid.as_str(), "steered hi"],
    ] {
        let out = run_oir(&root, &args).await;
        let text = combined(&out);
        let __a = !out.status.success();
        assert!(__a, "{args:?} on an idle session must fail: {text}");
        let __a = text.contains(&format!("-s {sid}"));
        assert!(__a, "refusal points at -s resume: {text}");
    }
    let __m = "refused idle turns made no model request";
    assert_eq!(bodies.lock().unwrap().len(), bodies_before, "{__m}");
    server.abort();
    finish(&root).await;
}
fn hold_all(_body: &str) -> bool {
    true
}
#[tokio::test]
async fn e2e_stop_cancels_running_turn_exit_130() {
    let root = temp_root("stop");
    let (base, _bodies, server) = start_mock_hold(reply_for, hold_all).await;
    write_config(&root, &base);
    let child = support::command(&root, "work", &["-p", "wait", "--output-format", "json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn run");
    let start = tokio::time::Instant::now();
    let id = loop {
        let out = run_oir(&root, &["session", "list"]).await;
        let listed = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = listed.lines().find(|l| l.contains("running"))
            && let Some(id) = line.split_whitespace().next()
        {
            break id.to_owned();
        }
        let __a = start.elapsed() < Duration::from_secs(10);
        assert!(__a, "never saw running session: {listed}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let out = run_ok(&root, &["session", "stop", &id]).await;
    assert!(String::from_utf8_lossy(&out.stdout).contains("stopped"));
    let __g0 = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output()).await;
    let output = __g0.expect("child timed out").expect("child output");
    let code = output.status.code();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("result json");
    assert_eq!(value["stop_reason"], "cancelled");
    assert_eq!(value["is_error"], false);
    assert_eq!(code, Some(130), "cancelled exit code: {code:?}");
    server.abort();
    finish(&root).await;
}
#[tokio::test]
async fn e2e_child_session_refuses_queue_and_run() {
    let root = temp_root("child-refuse");
    let (base, bodies, server) = start_mock(delegate_reply).await;
    write_config(&root, &base);
    write_worker(&root);
    let __c2 = run_result(&root, &["-p", "delegate child", "--output-format", "json"]);
    let root_sid = __c2.await["session_id"]
        .as_str()
        .expect("root sid")
        .to_owned();
    let seen = bodies.lock().expect("bodies").clone();
    let child_id = seen
        .iter()
        .find_map(|b| {
            let marker = "Started background subagent job s_";
            let at = b.find(marker)?;
            let rest = &b[at + marker.len() - 2..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            Some(id)
        })
        .expect("child id in ack body");
    assert_ne!(child_id, root_sid);
    let requests_before = seen.len();
    for (label, args) in [
        (
            "queue on an idle child must fail",
            vec!["session", "queue", child_id.as_str(), "hello child"],
        ),
        (
            "Run on a child session must fail",
            vec!["-p", "run child directly", "--session", child_id.as_str()],
        ),
    ] {
        let out = run_oir(&root, &args).await;
        let text = combined(&out);
        assert!(!out.status.success(), "{label}: {text}");
        let __a = text.contains("agent_prompt");
        assert!(__a, "refusal points at agent_prompt: {text}");
    }
    let __a = bodies.lock().expect("bodies").len();
    assert_eq!(__a, requests_before, "refused turns made no model request");
    server.abort();
    finish(&root).await;
}
