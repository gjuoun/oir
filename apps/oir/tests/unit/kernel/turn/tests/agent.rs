use super::*;
#[tokio::test]
async fn turn_agent_worker_direct_call_cannot_spawn() {
    let agent_args = json!({"preset": "worker", "task": "find x"}).to_string();
    let nested_args = json!({"preset": "worker", "task": "nested"}).to_string();
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "agent-worker-nested",
        "delegate",
        vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")],
        vec![
            tc("call_nested", "agent_prompt", &nested_args),
            tr("CHILD REPORT"),
        ],
        Limits::default(),
    )
    .await;
    assert!((2..=4).contains(&outcome.steps));
    assert!(bodies.lock().expect("bodies").len() >= 4);
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let __g0 = child_events.iter().find(|e| e.kind == "tool_result");
    let result_ev = __g0.expect("child tool_result");
    let payload = parse_json(&result_ev.payload);
    assert_eq!(payload["is_error"], true);
    let __a0 = payload["content"].as_str().unwrap();
    has(__a0, "subagents cannot spawn subagents");
    assert_eq!(child_sessions(&fx.store, &child_id).len(), 0);
}
#[tokio::test]
async fn turn_agent_worker_inherits_parent_read_only() {
    let fx_probe = fixture("agent-readonly-probe");
    let target = fx_probe.dir.join("nope.txt");
    let agent_args =
        json!({"preset": "worker", "task": "search", "type": "explore", "background": false})
            .to_string();
    let write_args = json!({"path": target.to_string_lossy(), "content": "bad"}).to_string();
    let __a0 = "agent-readonly";
    let __a1 = "delegate search";
    let __a2 = vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")];
    let __a3 = vec![tc("call_w", "write", &write_args), tr("WORKER REPORT")];
    let __t = run_routed_seq_continue(__a0, __a1, __a2, __a3, Limits::default());
    let (fx, _bodies, _outcome) = __t.await;
    assert!(target.exists());
    let (child_info_id, _s) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_info_id).unwrap().unwrap();
    assert_eq!(child_info.agent, "worker");
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let denial = child_events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("child tool_result");
    let payload = parse_json(&denial.payload);
    assert_eq!(payload["is_error"], false);
    let parent_events = events_of(&fx);
    assert!(
        parent_events
            .iter()
            .any(|e| e.payload.contains("WORKER REPORT"))
    );
}
#[tokio::test]
async fn turn_agent_fork_inherits_parent_history() {
    let agent_args = json!({"preset": "worker", "task": "continue", "context": "fork"}).to_string();
    let __a0 = "agent-fork";
    let __a1 = "parent unique-history-marker";
    let __a2 = vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")];
    let __t = run_routed_seq_continue(__a0, __a1, __a2, vec![tr("FORK REPORT")], Limits::default());
    let (fx, bodies, _outcome) = __t.await;
    let seen = bodies.lock().expect("bodies");
    assert!(seen.len() >= 3);
    let child_req = child_body(&seen).expect("child request");
    has(child_req, "unique-history-marker");
    drop(seen);
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_info = fx.store.get_session(&child_id).unwrap().expect("child");
    let child_path = fx.store.head_path(&child_id).unwrap();
    let parent_events = events_of(&fx);
    let parent_assistant = parent_events
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert_eq!(child_path[1].id, parent_assistant.id);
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
    let payload = parse_json(&result_ev.payload);
    let __a0 = payload["content"].as_str().unwrap();
    has(__a0, "Started background subagent job");
    assert!(parent_events.iter().any(|e| e.kind == "context"
        && e.payload.contains("<agent-result")
        && e.payload.contains("FORK REPORT")));
}
#[tokio::test]
async fn turn_agent_always_background_ack() {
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
        set_case(tag);
        let agent_args = serde_json::to_string(&input).unwrap();
        let __a0 = tag;
        let __a1 = "delegate";
        let __a2 = vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")];
        let __a3 = vec![tr("CHILD REPORT")];
        let __t = run_routed_seq_continue(__a0, __a1, __a2, __a3, Limits::default());
        let (fx, bodies, outcome) = __t.await;
        assert!((2..=3).contains(&outcome.steps));
        let seen = bodies.lock().expect("bodies").clone();
        assert!(seen.len() >= 3, "{tag}");
        let events = events_of(&fx);
        let seq = kinds(&fx.store, &fx.sid);
        let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
        let __a = pos("agent_spawn") < pos("tool_result") && pos("tool_result") < pos("context");
        assert!(__a, "{tag}");
        let result_ev = events
            .iter()
            .find(|e| e.kind == "tool_result")
            .expect("tool_result");
        let payload = parse_json(&result_ev.payload);
        assert_eq!(payload["is_error"], false, "{tag}");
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
        assert!(spawn.get("background").is_none(), "{tag}");
        assert_eq!(spawn["preset"], "worker", "{tag}");
        assert_eq!(spawn["description"], "test worker", "{tag}");
        has(content, "Started background subagent job");
        lacks(content, "CHILD REPORT");
        assert_eq!(reports.len(), 1, "{tag}");
        let report = parse_json(&reports[0].payload);
        has(report["text"].as_str().unwrap(), "CHILD REPORT");
        assert_eq!(report["outcome"], "ok", "{tag}");
        assert_eq!(report["source"], "harness", "{tag}");
        let (child_id, spawn_id) = job_id_from_spawn(&fx.store, &fx.sid);
        let __c1 = fx.store.get_session(&child_id);
        let child = __c1.unwrap().expect("child session");
        assert_eq!(child.parent_session, fx.sid, "{tag}");
        assert_eq!(child.spawn_event, Some(spawn_id), "{tag}");
        assert_eq!(child.agent, "worker", "{tag}");
        assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"], "{tag}");
        assert!(
            parent_bodies(&seen)
                .iter()
                .any(|b| b.contains("CHILD REPORT")),
            "{tag}"
        );
    }
}
