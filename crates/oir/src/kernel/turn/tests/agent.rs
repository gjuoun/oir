use super::agent_support::*;
use super::*;

#[tokio::test]
async fn turn_agent_tool_runs_child_session_fresh() {
    let agent_args = serde_json::to_string(&json!({"preset": "worker", "task": "find x"})).unwrap();
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "agent-fresh",
        "delegate",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("DONE")),
        ],
        vec![sse_resp(&text_sse("CHILD REPORT"))],
        Limits::default(),
    )
    .await;
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    assert!(
        bodies.lock().expect("bodies").len() >= 3,
        "parent+child+parent"
    );
    let seq = kinds(&fx.store, &fx.sid);
    let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
    assert!(
        pos("agent_spawn") < pos("tool_result") && pos("tool_result") < pos("context"),
        "{seq:?}"
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[3].payload).unwrap();
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap()
            .contains("Started background subagent job"),
        "{payload}"
    );
    assert!(
        !payload["content"]
            .as_str()
            .unwrap()
            .contains("CHILD REPORT"),
        "{payload}"
    );
    let report_ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("report");
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    assert!(
        report["text"].as_str().unwrap().contains("CHILD REPORT"),
        "{report}"
    );
    assert_eq!(report["outcome"], "ok", "{report}");
    assert_eq!(report["source"], "harness", "{report}");
    let (child_id, spawn_id) = job_id_from_spawn(&fx.store, &fx.sid);
    let child = fx
        .store
        .get_session(&child_id)
        .unwrap()
        .expect("child session");
    assert_eq!(child.parent_session, fx.sid);
    assert_eq!(child.spawn_event, Some(spawn_id));
    assert_eq!(child.agent, "worker");
    assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"]);
}

#[tokio::test]
async fn turn_agent_worker_direct_call_cannot_spawn() {
    // Rule 14 (OIR-175): a worker child direct agent_prompt call is
    // rejected and creates no grandchild session.
    let agent_args = serde_json::to_string(&json!({"preset": "worker", "task": "find x"})).unwrap();
    let nested_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "nested"})).unwrap();
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "agent-worker-nested",
        "delegate",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("DONE")),
        ],
        vec![
            sse_resp(&tool_call_sse("call_nested", "agent_prompt", &nested_args)),
            sse_resp(&text_sse("CHILD REPORT")),
        ],
        Limits::default(),
    )
    .await;
    assert!((2..=4).contains(&outcome.steps), "{outcome:?}");
    assert!(
        bodies.lock().expect("bodies").len() >= 4,
        "parent+child+child+parent"
    );
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let result_ev = child_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("child tool_result");
    let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
    assert_eq!(payload["is_error"], true, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap()
            .contains("subagents cannot spawn subagents"),
        "{payload}"
    );
    assert!(
        child_sessions(&fx.store, &child_id).is_empty(),
        "no grandchild session created"
    );
}
#[tokio::test]
async fn turn_agent_worker_inherits_parent_read_only() {
    let fx_probe = fixture("agent-readonly-probe");
    let target = fx_probe.dir.join("nope.txt");
    let agent_args = serde_json::to_string(
        &json!({"preset": "worker", "task": "search", "type": "explore", "background": false}),
    )
    .unwrap();
    let write_args =
        serde_json::to_string(&json!({"path": target.to_string_lossy(), "content": "bad"}))
            .unwrap();
    let (fx, _bodies, _outcome) = run_routed_seq_continue(
        "agent-readonly",
        "delegate search",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("DONE")),
        ],
        vec![
            sse_resp(&tool_call_sse("call_w", "write", &write_args)),
            sse_resp(&text_sse("WORKER REPORT")),
        ],
        Limits::default(),
    )
    .await;
    assert!(
        target.exists(),
        "worker write lands with no permission gate (OIR-90)"
    );
    let (child_info_id, _s) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_info_id).unwrap().unwrap();
    assert_eq!(child_info.agent, "worker");
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let denial = child_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("child tool_result");
    let payload: serde_json::Value = serde_json::from_str(&denial.payload).unwrap();
    assert_eq!(payload["is_error"], false, "{payload}");
    // Parent still receives the explore report.
    let parent_events = fx.store.head_path(&fx.sid).unwrap();
    assert!(
        parent_events
            .iter()
            .any(|e| e.payload.contains("WORKER REPORT"))
    );
}

#[tokio::test]
async fn turn_agent_fork_inherits_parent_history() {
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "continue", "context": "fork"}))
            .unwrap();
    let (fx, bodies, _outcome) = run_routed_seq_continue(
        "agent-fork",
        "parent unique-history-marker",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("DONE")),
        ],
        vec![sse_resp(&text_sse("FORK REPORT"))],
        Limits::default(),
    )
    .await;
    let seen = bodies.lock().expect("bodies");
    assert!(seen.len() >= 3, "parent+child+parent requests");
    let child_req = child_body(&seen).expect("child request");
    assert!(
        child_req.contains("unique-history-marker"),
        "child request carries inherited parent history: {child_req}"
    );
    drop(seen);
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_id).unwrap().expect("child");
    let child_path = fx.store.head_path(&child_id).unwrap();
    let parent_events = fx.store.head_path(&fx.sid).unwrap();
    let parent_assistant = parent_events
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert_eq!(
        child_path[1].id, parent_assistant.id,
        "fork anchors on parent assistant"
    );
    assert!(
        child_path
            .iter()
            .any(|e| e.payload.contains("unique-history-marker"))
    );
    assert!(child_info.head.is_some());
    let result_ev = parent_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
    assert!(
        payload["content"]
            .as_str()
            .unwrap()
            .contains("Started background subagent job"),
        "{payload}"
    );
    assert!(
        parent_events.iter().any(|e| e.kind == "context"
            && e.payload.contains("<agent-result")
            && e.payload.contains("FORK REPORT")),
        "{parent_events:?}"
    );
}

#[tokio::test]
async fn turn_agent_always_background_ack() {
    // Jobs always run in the background: no agent_prompt input waits
    // inline (a legacy background field is ignored); the call acks at
    // once and the report lands as a context agent-result at the step-boundary drain.
    for (tag, input) in [
        (
            "agent-default-bg",
            json!({"preset": "worker", "task": "find x"}),
        ),
        (
            "agent-legacy-bg-field",
            json!({"preset": "worker", "task": "find x", "background": false}),
        ),
    ] {
        let agent_args = serde_json::to_string(&input).unwrap();
        let (fx, bodies, outcome) = run_routed_seq_continue(
            tag,
            "delegate",
            vec![
                sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
                sse_resp(&text_sse("DONE")),
            ],
            vec![sse_resp(&text_sse("CHILD REPORT"))],
            Limits::default(),
        )
        .await;
        assert!((2..=3).contains(&outcome.steps), "{tag}: {outcome:?}");
        let seen = bodies.lock().expect("bodies").clone();
        assert!(seen.len() >= 3, "{tag}: parent+child+parent requests");
        let events = fx.store.head_path(&fx.sid).unwrap();
        let result_ev = events
            .iter()
            .find(|e| e.kind == "tool_result")
            .expect("tool_result");
        let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
        assert_eq!(payload["is_error"], false, "{tag}: {payload}");
        let content = payload["content"].as_str().unwrap_or_default();
        let reports: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
            .collect();
        let spawn: serde_json::Value = serde_json::from_str(
            &events
                .iter()
                .find(|e| e.kind == "agent_spawn")
                .expect("agent_spawn")
                .payload,
        )
        .unwrap();
        assert!(spawn.get("background").is_none(), "{tag}: {spawn}");
        assert_eq!(spawn["preset"], "worker", "{tag}: {spawn}");
        assert_eq!(
            spawn["description"], "test worker",
            "{tag}: spawn description is the preset description: {spawn}"
        );
        assert!(
            content.contains("Started background subagent job"),
            "{tag}: ack, not the report: {content}"
        );
        assert!(!content.contains("CHILD REPORT"), "{tag}: {content}");
        assert_eq!(
            reports.len(),
            1,
            "{tag}: report as agent-result context: {events:?}"
        );
        assert!(
            parent_bodies(&seen)
                .iter()
                .any(|b| b.contains("CHILD REPORT")),
            "{tag}: some parent request carries the report"
        );
    }
}
