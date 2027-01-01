use super::*;
#[tokio::test]
async fn codemode_agent_fresh_child_report_isolated() {
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "cm-agent-fresh",
        "delegate via codemode",
        vec![
            codemode_sse(
                "call_cm",
                "return await tools.agent_prompt({ preset: 'worker', task: 'fresh child work' });",
            ),
            tr("PARENT DONE"),
        ],
        vec![tr("CHILD REPORT")],
        Limits::default(),
    )
    .await;
    assert!((2..=3).contains(&outcome.steps));
    let seen = bodies.lock().expect("bodies").clone();
    assert!(seen.len() >= 3);
    has(
        child_body(&seen).expect("child request"),
        "fresh child work",
    );
    let seq = kinds(&fx.store, &fx.sid);
    let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
    assert!(pos("tool_result") < pos("context"));
    assert!(!seq.contains(&"agent_spawn".to_owned()));
    let events = events_of(&fx);
    let payload = parse_json(&events[2].payload);
    assert_eq!(payload["name"], "codemode");
    assert_eq!(payload["is_error"], false);
    let __a0 = "Started background subagent job";
    has(payload["content"].as_str().unwrap_or_default(), __a0);
    lacks(
        payload["content"].as_str().unwrap_or_default(),
        "CHILD REPORT",
    );
    let report_ev2 = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("report");
    let report = parse_json(&report_ev2.payload);
    has(report["text"].as_str().unwrap(), "CHILD REPORT");
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1);
    let child = &children[0];
    assert_eq!(child.agent, "worker");
    assert_eq!(child.spawn_event, None);
    assert_eq!(kinds(&fx.store, &child.id), ["user", "assistant"]);
}
#[tokio::test]
async fn codemode_agent_worker_child_cannot_spawn_or_peer() {
    let agent_args = json!({ "preset": "worker", "task": "child work" }).to_string();
    for (tag, prompt, script, limits) in [
        (
            "cm-agent-worker-peer",
            "delegate nested peer via codemode",
            "return await tools.peer_prompt({ peer: 'worker', task: 'nested' });",
            Limits::default(),
        ),
        (
            "cm-agent-worker",
            "delegate nested via codemode",
            "return await tools.agent_prompt({ preset: 'worker', task: 'nested' });",
            Limits::from_parts(6),
        ),
    ] {
        set_case(tag);
        let __a0 = tag;
        let __a1 = prompt;
        let __a2 = vec![tc("call_a", "agent_prompt", &agent_args), tr("PARENT DONE")];
        let __a3 = vec![codemode_sse("call_cm", script), tr("CHILD REPORT")];
        let __t = run_routed_seq_continue(__a0, __a1, __a2, __a3, limits);
        let (fx, bodies, outcome) = __t.await;
        assert!((2..=4).contains(&outcome.steps));
        assert!(bodies.lock().expect("bodies").len() >= 4, "{tag}");
        let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
        let child_events = fx.store.head_path(&child_id).unwrap();
        let cm = child_events
            .iter()
            .find(|e| e.kind == "tool_result" && e.payload.contains("codemode"))
            .expect("child codemode tool_result");
        let payload = parse_json(&cm.payload);
        let content = payload["content"].as_str().unwrap_or_default();
        assert!(content.contains("error:") && content.contains("subagents cannot spawn subagents"));
        assert_eq!(child_sessions(&fx.store, &child_id).len(), 0);
    }
}
