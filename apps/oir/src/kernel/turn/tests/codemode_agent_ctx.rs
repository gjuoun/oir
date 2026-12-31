use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_ctx_fork_inherits_parent_history() {
    let (fx, bodies, outcome) = run_routed_seq_continue(
        "cm-agent-fork",
        "parent history marker",
        vec![
            codemode_sse(
                "call_cm",
                "return await tools.agent_prompt({ preset: 'worker', task: 'forked task marker', context: 'fork' });",
            ),
            sse_resp(&text_sse("DONE")),
        ],
        vec![sse_resp(&text_sse("FORK REPORT"))],
        Limits::default(),
    )
    .await;
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert!(seen.len() >= 3, "parent+child+parent requests");
    let child_req = child_body(&seen).expect("child request").clone();
    assert!(
        child_req.contains("parent history marker"),
        "fork child request carries parent history: {child_req}"
    );
    assert!(
        child_req.contains("forked task marker"),
        "fork child request carries the task: {child_req}"
    );
    assert!(
        child_req.contains("call_cm"),
        "seed tool_result anchors on the outer codemode tool_use id: {child_req}"
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let seq = kinds(&fx.store, &fx.sid);
    let pos = |k: &str| seq.iter().position(|x| x == k).expect(k);
    assert!(pos("tool_result") < pos("context"), "{seq:?}");
    let ack_ev = events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("codemode ack");
    let payload: serde_json::Value = serde_json::from_str(&ack_ev.payload).unwrap();
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("Started background subagent job"),
        "script gets the ack: {payload}"
    );
    assert!(
        events.iter().any(|e| e.kind == "context"
            && e.payload.contains("<agent-result")
            && e.payload.contains("FORK REPORT")),
        "{events:?}"
    );
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one fork child session");
    let child_path = fx.store.head_path(&children[0].id).unwrap();
    let parent_assistant = events.iter().find(|e| e.kind == "assistant").unwrap();
    assert_eq!(
        child_path[1].id, parent_assistant.id,
        "fork anchors on the parent assistant event"
    );
    let anchored = child_path
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("fork seed tool_result");
    let seed_payload: serde_json::Value = serde_json::from_str(&anchored.payload).unwrap();
    assert_eq!(seed_payload["tool_use_id"], "call_cm", "{seed_payload}");
    assert!(
        seed_payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("forked task marker"),
        "{seed_payload}"
    );
}
