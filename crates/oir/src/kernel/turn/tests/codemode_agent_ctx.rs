use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_ctx_fork_inherits_parent_history() {
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'forked task marker', context: 'fork' });",
        ),
        sse_resp(&text_sse("FORK REPORT")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-fork",
        responses,
        "parent history marker",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[1].contains("parent history marker"),
        "fork child request carries parent history: {}",
        seen[1]
    );
    assert!(
        seen[1].contains("forked task marker"),
        "fork child request carries the task: {}",
        seen[1]
    );
    assert!(
        seen[1].contains("call_cm"),
        "seed tool_result anchors on the outer codemode tool_use id: {}",
        seen[1]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "tool_result",
            "agent_report",
            "assistant"
        ]
    );
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("Started background subagent job"),
        "script gets the ack: {payload}"
    );
    assert!(
        events
            .iter()
            .any(|e| e.kind == "agent_report" && e.payload.contains("FORK REPORT")),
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
