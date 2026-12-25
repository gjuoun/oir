use super::agent_support::*;
use super::*;

#[tokio::test]
async fn turn_agent_tool_runs_child_session_fresh() {
    let agent_args = serde_json::to_string(&json!({"task": "find x"})).unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
        sse_resp(&text_sse("CHILD REPORT")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "agent-fresh",
        responses,
        "delegate",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        3,
        "parent+child+parent requests"
    );
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "agent_spawn",
            "tool_result",
            "assistant"
        ]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[3].payload).unwrap();
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap()
            .contains("CHILD REPORT"),
        "{payload}"
    );
    let (child_id, spawn_id) = child_id_from_spawn(&fx.store, &fx.sid);
    let child = fx
        .store
        .get_session(&child_id)
        .unwrap()
        .expect("child session");
    assert_eq!(child.parent_session, fx.sid);
    assert_eq!(child.spawn_event, spawn_id);
    assert_eq!(child.agent, "worker");
    assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"]);
}

#[tokio::test]
async fn turn_agent_tool_rejects_off_and_depth() {
    for (tag, limits, mode, needle) in [
        ("agent-off", Limits::default(), Subagents::Off, "turned off"),
        (
            "agent-depth",
            Limits::from_parts(6, 0),
            Subagents::On,
            "subagent_max_depth",
        ),
    ] {
        let agent_args = serde_json::to_string(&json!({"task": "find x"})).unwrap();
        let responses = vec![
            sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
            sse_resp(&text_sse("FINAL")),
        ];
        let (fx, bodies, _outcome) =
            run_with_responses(tag, responses, "delegate", limits, mode).await;
        assert_eq!(
            bodies.lock().expect("bodies").len(),
            2,
            "{tag}: no child request"
        );
        let events = fx.store.head_path(&fx.sid).unwrap();
        assert!(
            events.iter().all(|e| e.kind != "agent_spawn"),
            "{tag}: rejected spawn creates no child session (no agent_spawn): {events:?}"
        );
        let result_ev = events
            .iter()
            .find(|e| e.kind == "tool_result")
            .expect("tool_result");
        let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
        assert_eq!(payload["is_error"], true, "{tag}: {payload}");
        assert!(
            payload["content"].as_str().unwrap().contains(needle),
            "{tag}: reason mentions {needle}: {payload}"
        );
    }
}

#[tokio::test]
async fn turn_agent_worker_inherits_parent_read_only() {
    let fx_probe = fixture("agent-readonly-probe");
    let target = fx_probe.dir.join("nope.txt");
    drop(fx_probe);
    let agent_args = serde_json::to_string(&json!({"task": "search", "type": "explore"})).unwrap();
    let write_args =
        serde_json::to_string(&json!({"path": target.to_string_lossy(), "content": "bad"}))
            .unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
        sse_resp(&tool_call_sse("call_w", "write", &write_args)),
        sse_resp(&text_sse("WORKER REPORT")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, _bodies, _outcome) = run_with_responses_gate(
        "agent-readonly",
        responses,
        "delegate search",
        Limits::default(),
        Subagents::On,
        PermissionMode::ReadOnly,
    )
    .await;
    assert!(
        !target.exists(),
        "worker child in read-only parent denies write"
    );
    let (child_info_id, _s) = child_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_info_id).unwrap().unwrap();
    assert_eq!(child_info.agent, "worker");
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let denial = child_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("child tool_result");
    let payload: serde_json::Value = serde_json::from_str(&denial.payload).unwrap();
    assert_eq!(payload["is_error"], true, "{payload}");
    let content = payload["content"].as_str().unwrap();
    assert!(
        content.contains("read-only") || content.contains("deny") || content.contains("blocked"),
        "gate denial wording: {content}"
    );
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
        serde_json::to_string(&json!({"task": "continue", "context": "fork"})).unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
        sse_resp(&text_sse("FORK REPORT")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, bodies, _outcome) = run_with_responses(
        "agent-fork",
        responses,
        "parent unique-history-marker",
        Limits::default(),
        Subagents::On,
    )
    .await;
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[1].contains("unique-history-marker"),
        "child request carries inherited parent history: {}",
        seen[1]
    );
    drop(seen);
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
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
    assert_ne!(child_info.head, "");
    let result_ev = parent_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
    assert!(
        payload["content"].as_str().unwrap().contains("FORK REPORT"),
        "{payload}"
    );
}
