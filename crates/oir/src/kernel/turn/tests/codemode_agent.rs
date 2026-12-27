use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_fresh_child_report_isolated() {
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ task: 'fresh child work' });",
        ),
        sse_resp(&text_sse("CHILD REPORT")),
        sse_resp(&text_sse("PARENT DONE")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-fresh",
        responses,
        "delegate via codemode",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[1].contains("fresh child work"),
        "child request carries the task: {}",
        seen[1]
    );
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "tool_result",
            "agent_report",
            "assistant"
        ],
        "no agent_spawn in parent; the drained job report lands as agent_report"
    );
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
    let report: serde_json::Value = serde_json::from_str(&events[3].payload).unwrap();
    assert_eq!(report["report"], "CHILD REPORT", "{report}");
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one child session");
    let child = &children[0];
    assert_eq!(child.agent, "general");
    assert_eq!(
        child.spawn_event, "",
        "detached spawn leaves spawn_event empty"
    );
    assert_eq!(kinds(&fx.store, &child.id), ["user", "assistant"]);
}

#[tokio::test]
async fn codemode_agent_off_and_depth_error_string_in_js() {
    let script = "return await tools.agent_prompt({ task: 'x' });";
    for (tag, limits, mode, needle) in [
        (
            "cm-agent-off",
            Limits::default(),
            Subagents::Off,
            "turned off",
        ),
        (
            "cm-agent-depth",
            Limits::from_parts(6, 0),
            Subagents::On,
            "subagent_max_depth",
        ),
    ] {
        let responses = vec![
            codemode_sse("call_cm", script),
            sse_resp(&text_sse("FINAL")),
        ];
        let (fx, bodies, _outcome) =
            run_with_responses(tag, responses, "delegate via codemode", limits, mode).await;
        assert_eq!(
            bodies.lock().expect("bodies").len(),
            2,
            "{tag}: no child request"
        );
        assert_eq!(
            kinds(&fx.store, &fx.sid),
            ["user", "assistant", "tool_result", "assistant"],
            "{tag}"
        );
        let events = fx.store.head_path(&fx.sid).unwrap();
        let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
        let content = payload["content"].as_str().unwrap_or_default();
        assert!(
            content.contains("error:") && content.contains(needle),
            "{tag}: error string mentions {needle}: {content}"
        );
        assert_eq!(payload["is_error"], false, "{tag}: {payload}");
        assert!(
            child_sessions(&fx.store, &fx.sid).is_empty(),
            "{tag}: rejection creates no child session"
        );
    }
}

#[tokio::test]
async fn codemode_agent_worker_child_cannot_spawn() {
    let agent_args = serde_json::to_string(&json!({ "task": "child work" })).unwrap();
    let script = "return await tools.agent_prompt({ task: 'nested' });";
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        codemode_sse("call_cm", script),
        sse_resp(&text_sse("CHILD REPORT")),
        sse_resp(&text_sse("PARENT DONE")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-worker",
        responses,
        "delegate nested via codemode",
        Limits::from_parts(6, 3),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        4,
        "parent + child(codemode, coderesult) + parent"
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
        content.contains("error:") && content.contains("does not allow starting subagent jobs"),
        "worker child cannot spawn: {content}"
    );
    assert!(
        child_sessions(&fx.store, &child_id).is_empty(),
        "no grandchild session created"
    );
}
