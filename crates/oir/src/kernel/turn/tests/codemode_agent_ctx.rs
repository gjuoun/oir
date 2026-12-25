use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_ctx_fork_inherits_parent_history() {
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent({ task: 'forked task marker', context: 'fork' });",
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
        ["user", "assistant", "tool_result", "assistant"]
    );
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("FORK REPORT"),
        "{payload}"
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

#[tokio::test]
async fn codemode_agent_ctx_worktree_isolates_child_cwd() {
    let mut fx = fixture("cm-agent-wt");
    let data_dir = temp_dir("cm-agent-wt-data");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&fx.dir)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.email=t@example.com",
        "-c",
        "user.name=t",
        "commit",
        "--allow-empty",
        "-q",
        "-m",
        "init",
    ]);
    let bash_args = serde_json::to_string(&json!({ "command": "pwd" })).unwrap();
    let responses = Arc::new(vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent({ task: 'wt task', isolation: 'worktree' });",
        ),
        sse_resp(&tool_call_sse("call_b", "bash", &bash_args)),
        sse_resp(&text_sse("WT REPORT")),
        sse_resp(&text_sse("DONE")),
    ]);
    let resp = responses.clone();
    let (base, bodies, server) = start_mock(move |n| resp[(n - 1).min(resp.len() - 1)].clone());
    let gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let tctx = ToolCtx {
        cwd: fx.dir.clone(),
        data_dir: Some(data_dir.clone()),
        session: None,
        bash_timeout_ms: None,
    };
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "worktree job",
            &params(10),
            &gate,
            &tctx,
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
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 4, "parent+child(bash)+child+parent requests");
    assert!(
        seen[2].contains("worktrees"),
        "child bash pwd ran inside data_dir/worktrees: {}",
        seen[2]
    );
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one worktree child session");
    assert!(
        children[0].cwd.contains("worktrees"),
        "child cwd points at the worktree: {}",
        children[0].cwd
    );
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&fx.dir)
        .output()
        .expect("git status");
    let porcelain = String::from_utf8_lossy(&status.stdout);
    let dirty: Vec<&str> = porcelain
        .lines()
        .filter(|line| !line.starts_with("?? oir.db"))
        .collect();
    assert!(dirty.is_empty(), "parent workspace unchanged: {dirty:?}");
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("WT REPORT"),
        "{payload}"
    );
}

#[tokio::test]
async fn codemode_agent_ctx_output_schema_returns_structured_report() {
    let schema = json!({
        "type": "object",
        "properties": { "answer": { "type": "string" } },
        "required": ["answer"]
    });
    let script = format!(
        "return await tools.agent({{ task: 'structured task', output_schema: {schema} }});"
    );
    let responses = vec![
        codemode_sse("call_cm", &script),
        sse_resp(&text_sse("{\"answer\":\"ok-42\"}")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-schema",
        responses,
        "structured delegation",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[1].contains("Your final message must be a single JSON value"),
        "child system carries schema instructions: {}",
        seen[1]
    );
    assert!(
        seen[1].contains("JSON Schema") && seen[1].contains("answer"),
        "child system carries the schema body: {}",
        seen[1]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    let content = payload["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("{\"answer\":\"ok-42\"}") || content.contains("ok-42"),
        "structured report reaches the codemode result: {content}"
    );
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 1, "one child");
}
