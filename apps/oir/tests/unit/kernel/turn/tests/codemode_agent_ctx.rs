use super::*;
#[tokio::test]
async fn codemode_agent_ctx_fork_inherits_parent_history() {
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "cm-agent-fork",
        "parent history marker",
        vec![codemode_sse("call_cm",
    "return await tools.agent_prompt({ preset: 'worker', task: 'forked task marker', context: 'fork'
    });",), tr("DONE"),],
        vec![tr("FORK REPORT")],
        Limits::default(),
    )
    .await;
    assert!((2..=3).contains(&outcome.steps));
    let seen = bodies.lock().expect("bodies").clone();
    assert!(seen.len() >= 3);
    let child_req = child_body(&seen).expect("child request").clone();
    has(&child_req, "parent history marker");
    has(&child_req, "forked task marker");
    has(&child_req, "call_cm");
    let events = events_of(&fx);
    let seq = kinds(&fx.store, &fx.sid);
    let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
    assert!(pos("tool_result") < pos("context"));
    let payload = parse_json(&events[2].payload);
    let __a0 = "Started background subagent job";
    has(payload["content"].as_str().unwrap_or_default(), __a0);
    assert!(events.iter().any(|e| e.kind == "context"
        && e.payload.contains("<agent-result")
        && e.payload.contains("FORK REPORT")));
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1);
    let child_path = fx.store.head_path(&children[0].id).unwrap();
    let parent_assistant = events.iter().find(|e| e.kind == "assistant").unwrap();
    assert_eq!(child_path[1].id, parent_assistant.id);
    let __g0 = child_path.iter().find(|e| e.kind == "tool_result");
    let anchored = __g0.expect("fork seed tool_result");
    let seed_payload = parse_json(&anchored.payload);
    assert_eq!(seed_payload["tool_use_id"], "call_cm");
    let __a0 = "forked task marker";
    has(seed_payload["content"].as_str().unwrap_or_default(), __a0);
}
