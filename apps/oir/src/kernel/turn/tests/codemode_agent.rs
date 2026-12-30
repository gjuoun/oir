use super::agent_support::*;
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
            sse_resp(&text_sse("PARENT DONE")),
        ],
        vec![sse_resp(&text_sse("CHILD REPORT"))],
        Limits::default(),
    )
    .await;
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert!(seen.len() >= 3, "parent+child+parent requests");
    assert!(
        child_body(&seen)
            .expect("child request")
            .contains("fresh child work"),
        "child request carries the task: {}",
        child_body(&seen).expect("child request")
    );
    let seq = kinds(&fx.store, &fx.sid);
    let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
    assert!(pos("tool_result") < pos("context"), "{seq:?}");
    assert!(!seq.contains(&"agent_spawn".to_owned()));
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("Started background subagent job"),
        "script gets the ack, not the report: {payload}"
    );
    assert!(
        !payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("CHILD REPORT"),
        "{payload}"
    );
    let report_ev2 = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("report");
    let report: serde_json::Value = serde_json::from_str(&report_ev2.payload).unwrap();
    assert!(
        report["text"].as_str().unwrap().contains("CHILD REPORT"),
        "{report}"
    );
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one child session");
    let child = &children[0];
    assert_eq!(child.agent, "worker");
    assert_eq!(
        child.spawn_event, None,
        "detached spawn leaves spawn_event empty"
    );
    assert_eq!(kinds(&fx.store, &child.id), ["user", "assistant"]);
}

#[tokio::test]
async fn codemode_agent_worker_child_cannot_peer() {
    // Rule 14 (OIR-175): a worker child codemode peer_prompt call is
    // rejected the same way agent_prompt is.
    let agent_args =
        serde_json::to_string(&json!({ "preset": "worker", "task": "child work" })).unwrap();
    let script = "return await tools.peer_prompt({ peer: 'worker', task: 'nested' });";
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "cm-agent-worker-peer",
        "delegate nested peer via codemode",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("PARENT DONE")),
        ],
        vec![
            codemode_sse("call_cm", script),
            sse_resp(&text_sse("CHILD REPORT")),
        ],
        Limits::default(),
    )
    .await;
    assert!((2..=4).contains(&outcome.steps), "{outcome:?}");
    assert!(
        bodies.lock().expect("bodies").len() >= 4,
        "parent + child(2) + parent"
    );
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let cm = child_events
        .iter()
        .find(|e| e.kind == "tool_result" && e.payload.contains("codemode"))
        .expect("child codemode tool_result");
    let payload: serde_json::Value = serde_json::from_str(&cm.payload).unwrap();
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("error:") && content.contains("subagents cannot spawn subagents"),
        "worker child cannot peer: {content}"
    );
    assert!(
        child_sessions(&fx.store, &child_id).is_empty(),
        "no peer session created from the worker child"
    );
}
#[tokio::test]
async fn codemode_agent_worker_child_cannot_spawn() {
    let agent_args =
        serde_json::to_string(&json!({ "preset": "worker", "task": "child work" })).unwrap();
    let script = "return await tools.agent_prompt({ preset: 'worker', task: 'nested' });";
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "cm-agent-worker",
        "delegate nested via codemode",
        vec![
            sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
            sse_resp(&text_sse("PARENT DONE")),
        ],
        vec![
            codemode_sse("call_cm", script),
            sse_resp(&text_sse("CHILD REPORT")),
        ],
        Limits::from_parts(6),
    )
    .await;
    assert!((2..=4).contains(&outcome.steps), "{outcome:?}");
    assert!(
        bodies.lock().expect("bodies").len() >= 4,
        "parent + child(2) + parent"
    );
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let cm = child_events
        .iter()
        .find(|e| e.kind == "tool_result" && e.payload.contains("codemode"))
        .expect("child codemode tool_result");
    let payload: serde_json::Value = serde_json::from_str(&cm.payload).unwrap();
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("error:") && content.contains("subagents cannot spawn subagents"),
        "worker child cannot spawn: {content}"
    );
    assert!(
        child_sessions(&fx.store, &child_id).is_empty(),
        "no grandchild session created"
    );
}
