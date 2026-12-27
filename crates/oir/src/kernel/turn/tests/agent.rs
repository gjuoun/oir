use super::agent_support::*;
use super::*;

#[tokio::test]
async fn turn_agent_tool_runs_child_session_fresh() {
    let agent_args =
        serde_json::to_string(&json!({"task": "find x", "background": false})).unwrap();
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
    assert_eq!(child.agent, "general");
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
    let agent_args =
        serde_json::to_string(&json!({"task": "search", "type": "explore", "background": false}))
            .unwrap();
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
    )
    .await;
    assert!(
        target.exists(),
        "worker write lands with no permission gate (OIR-90)"
    );
    let (child_info_id, _s) = child_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_info_id).unwrap().unwrap();
    assert_eq!(child_info.agent, "general");
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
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
        serde_json::to_string(&json!({"task": "continue", "context": "fork", "background": false}))
            .unwrap();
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

#[tokio::test]
async fn turn_agent_default_background_ack_and_explicit_false_foreground() {
    // (tag, agent input, expect background ack). No `background` input means
    // background (OIR-94); only an explicit false runs the child inline.
    for (tag, input, background) in [
        ("agent-default-bg", json!({"task": "find x"}), true),
        (
            "agent-explicit-fg",
            json!({"task": "find x", "background": false}),
            false,
        ),
    ] {
        let agent_args = serde_json::to_string(&input).unwrap();
        let responses = vec![
            sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
            sse_resp(&text_sse("CHILD REPORT")),
            sse_resp(&text_sse("DONE")),
        ];
        let (fx, bodies, outcome) =
            run_with_responses(tag, responses, "delegate", Limits::default(), Subagents::On).await;
        assert_eq!(outcome.steps, 2, "{tag}: {outcome:?}");
        let seen = bodies.lock().expect("bodies").clone();
        assert_eq!(seen.len(), 3, "{tag}: parent+child+parent requests");
        let events = fx.store.head_path(&fx.sid).unwrap();
        let result_ev = events
            .iter()
            .find(|e| e.kind == "tool_result")
            .expect("tool_result");
        let payload: serde_json::Value = serde_json::from_str(&result_ev.payload).unwrap();
        assert_eq!(payload["is_error"], false, "{tag}: {payload}");
        let content = payload["content"].as_str().unwrap_or_default();
        let reports: Vec<_> = events.iter().filter(|e| e.kind == "agent_report").collect();
        let spawn: serde_json::Value = serde_json::from_str(
            &events
                .iter()
                .find(|e| e.kind == "agent_spawn")
                .expect("agent_spawn")
                .payload,
        )
        .unwrap();
        assert_eq!(spawn["background"], background, "{tag}: {spawn}");
        if background {
            assert!(
                content.contains("Started background agent"),
                "{tag}: ack, not the report: {content}"
            );
            assert!(!content.contains("CHILD REPORT"), "{tag}: {content}");
            assert_eq!(
                reports.len(),
                1,
                "{tag}: report as agent_report: {events:?}"
            );
            assert!(
                seen[2].contains("CHILD REPORT"),
                "{tag}: next parent request carries the report: {}",
                seen[2]
            );
        } else {
            assert!(
                content.contains("CHILD REPORT"),
                "{tag}: foreground returns the report inline: {content}"
            );
            assert!(
                !content.contains("Started background agent"),
                "{tag}: {content}"
            );
            assert!(
                reports.is_empty(),
                "{tag}: no agent_report for a foreground child: {events:?}"
            );
        }
    }
}
