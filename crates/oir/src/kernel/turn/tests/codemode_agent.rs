use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_fresh_child_report_isolated() {
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent({ task: \"fresh child work\" });",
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
        ["user", "assistant", "tool_result", "assistant"],
        "no agent_spawn/agent_report in parent"
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("CHILD REPORT"),
        "{payload}"
    );
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one child session");
    let child = &children[0];
    assert_eq!(child.agent, "worker");
    assert_eq!(
        child.spawn_event, "",
        "detached spawn leaves spawn_event empty"
    );
    assert_eq!(kinds(&fx.store, &child.id), ["user", "assistant"]);
}

#[tokio::test]
async fn codemode_agent_off_and_depth_reject_in_js() {
    let script = "try { await tools.agent({ task: 'x' }); return 'spawned'; } catch (e) { return 'caught:' + e.message; }";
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
            content.contains("caught:") && content.contains(needle),
            "{tag}: catchable JS error mentions {needle}: {content}"
        );
        assert_eq!(payload["is_error"], false, "{tag}: {payload}");
        assert!(
            child_sessions(&fx.store, &fx.sid).is_empty(),
            "{tag}: rejection creates no child session"
        );
    }
}

#[tokio::test]
async fn codemode_agent_gate_deny_rejects_in_js() {
    let mut fx = fixture("cm-agent-gate");
    let script = "try { await tools.agent({ task: 'x' }); return 'spawned'; } catch (e) { return 'caught:' + e.message; }";
    let responses = Arc::new(vec![
        codemode_sse("call_cm", script),
        sse_resp(&text_sse("FINAL")),
    ]);
    let resp = responses.clone();
    let (base, bodies, server) = start_mock(move |n| resp[(n - 1).min(resp.len() - 1)].clone());
    let mut gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let mut rule = crate::kernel::rules::parse(crate::kernel::rules::Effect::Deny, "agent")
        .expect("deny rule");
    rule.trusted = true;
    gate.rules.add(rule);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "blocked agent via codemode",
            &params(10),
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(
        bodies.lock().expect("bodies").len(),
        2,
        "gate denial makes no child request"
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("caught:") && content.contains("permission gate"),
        "gate denial is catchable JS error: {content}"
    );
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        child_sessions(&fx.store, &fx.sid).is_empty(),
        "gate denial creates no child session"
    );
}

#[tokio::test]
async fn codemode_agent_worker_child_cannot_spawn() {
    let agent_args = serde_json::to_string(&json!({ "task": "child work" })).unwrap();
    let script = "try { await tools.agent({ task: 'nested' }); return 'spawned'; } catch (e) { return 'caught:' + e.message; }";
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent", &agent_args)),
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
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
    let child_events = fx.store.head_path(&child_id).unwrap();
    let cm = child_events
        .iter()
        .find(|e| e.kind == "tool_result" && e.payload.contains("codemode"))
        .expect("child codemode tool_result");
    let payload: serde_json::Value = serde_json::from_str(&cm.payload).unwrap();
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("caught:") && content.contains("does not allow starting sub-agents"),
        "worker child cannot spawn: {content}"
    );
    assert!(
        child_sessions(&fx.store, &child_id).is_empty(),
        "no grandchild session created"
    );
}
