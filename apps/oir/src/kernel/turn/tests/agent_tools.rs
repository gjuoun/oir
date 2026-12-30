use super::agent_support::*;
use super::*;

#[test]
fn worker_reachable_defs_filtered_by_template_tools() {
    let catalog = vec![
        McpToolDef {
            server: "slim".to_owned(),
            name: "call".to_owned(),
            description: "Call".to_owned(),
            input_schema: json!({"type": "object"}),
        },
        McpToolDef {
            server: "slim".to_owned(),
            name: "tools_search".to_owned(),
            description: "Search".to_owned(),
            input_schema: json!({"type": "object"}),
        },
    ];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let allowed: Arc<[String]> = Arc::from(vec![
        "codemode".to_owned(),
        "read".to_owned(),
        "bash".to_owned(),
        "mcp__slim__call".to_owned(),
    ]);
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
        Some(Arc::from("/work")),
        Some(Arc::from("<project_context>\nAGENTS\n</project_context>")),
        Some(sup),
        Some(allowed),
    );
    let names: Vec<String> = child.reachable_defs().into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["read", "bash", "codemode", "mcp__slim__call"]);
    assert!(!child.system.contains("  codemode —"));
    assert!(child.system.contains("- **MCP Servers**"));
    assert!(child.system.contains("  mcp__slim\n"));
    assert!(child.system.contains("  read — "));
    assert!(child.system.contains("  bash — "));
    assert!(!child.system.contains("  edit — "));
    assert!(
        child
            .system
            .contains("<project_context>\nAGENTS\n</project_context>")
    );
    assert!(child.system.ends_with("<cwd>\n/work\n</cwd>"));
    assert!(!child.system.contains("<rules>"));
}

#[tokio::test]
async fn worker_template_tools_reject_disallowed_codemode_and_direct_calls() {
    let mut fx = fixture("agent-tools-enforce");
    std::fs::write(fx.dir.join("AGENTS.md"), "PROJECT-RULE-MARKER").expect("write AGENTS.md");
    let target = fx.dir.join("blocked.txt");
    std::fs::write(&target, "orig").expect("write target");
    let worker_tpl = subagent::Template {
        name: "worker".to_owned(),
        description: "restricted worker".to_owned(),
        model: None,
        effort: Some("low".to_owned()),
        context: subagent::Context::Fresh,
        tools: Some(vec!["codemode".to_owned(), "read".to_owned()]),
        prompt: "Read only.".to_owned(),
    };
    let templates = Arc::new(vec![worker_tpl]);
    let spawn_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "try write"})).unwrap();
    let cm_script = format!(
        "const r = await tools.write({{ path: {:?}, content: 'nope' }}); return r;",
        target.to_string_lossy()
    );
    let edit_args = serde_json::to_string(&json!({
        "path": target.to_string_lossy(),
        "edits": [{"old_string": "orig", "new_string": "nope"}]
    }))
    .unwrap();
    let parents_seq: Arc<Vec<Vec<u8>>> = Arc::new(vec![
        sse_resp(&tool_call_sse("call_spawn", "agent_prompt", &spawn_args)),
        sse_resp(&text_sse("PARENT DONE")),
    ]);
    let children_seq: Arc<Vec<Vec<u8>>> = Arc::new(vec![
        codemode_sse("call_cm", &cm_script),
        sse_resp(&tool_call_sse("call_direct", "edit", &edit_args)),
        sse_resp(&text_sse("RESTRICTED DONE")),
    ]);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        let parents_seq = parents_seq.clone();
        let children_seq = children_seq.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let parents_seq = parents_seq.clone();
            let children_seq = children_seq.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let n = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    children_seq[n.min(children_seq.len() - 1)].clone()
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    parents_seq[n.min(parents_seq.len() - 1)].clone()
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate restricted",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            templates.clone(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    super::runner_support::continue_after_settle(
        &mut fx,
        base,
        &cancel,
        Limits::default(),
        &params(),
        templates,
        None,
    )
    .await;
    server.abort();
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    assert_eq!(
        std::fs::read_to_string(&target).expect("target unchanged"),
        "orig"
    );
    let seen = bodies.lock().expect("bodies");
    assert!(
        (6..=7).contains(&seen.len()),
        "parent + child(3) + parent + continue: {}",
        seen.len()
    );
    let child_req = child_body(&seen).expect("child request");
    let child_reqs: Vec<&String> = seen
        .iter()
        .filter(|b| b.contains("<active_agent"))
        .collect();
    assert!(
        child_req.contains("PROJECT-RULE-MARKER"),
        "child inherits root AGENTS.md: {child_req}"
    );
    assert!(
        child_req.contains(r#"<active_agent name=\"worker\"/>"#),
        "child carries active_agent tag: {child_req}"
    );
    assert!(child_reqs.len() >= 3, "child made 3 requests");
    assert!(
        child_reqs[1].contains("tool 'write' is not allowed for this subagent"),
        "codemode inner call rejected: {}",
        child_reqs[1]
    );
    assert!(
        child_reqs[2].contains("tool 'edit' is not allowed for this subagent"),
        "direct call rejected: {}",
        child_reqs[2]
    );
}

#[tokio::test]
async fn continue_keeps_stored_name() {
    use crate::kernel::turn::turn_subagent::prepare_agent_call;
    let mut fx = fixture("agent-continue-name");
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), true);
    let params = params();
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    // Bad name on a new job: error before any session is created.
    let err = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_bad",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "x", "name": "a b"}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .map(|_| ())
    .unwrap_err();
    assert!(err.contains("name must match"), "{err}");
    assert!(
        child_sessions(&fx.store, &fx.sid).is_empty(),
        "no session created for bad name"
    );
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "first", "name": "w1-qa"}),
        &tctx,
        &params,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare first");
    assert_eq!(prep.plan.name, "w1-qa");
    let job_id = prep.plan.job_id.clone();
    // Continue without a name and with a different name: both keep stored.
    for (call, extra) in [("call_2", json!({})), ("call_3", json!({"name": "other"}))] {
        let mut input = json!({"task": "again", "job_id": job_id});
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let prep2 = prepare_agent_call(
            &mut fx.store,
            &fx.sid,
            call,
            subagent::PROMPT_NAME,
            &input,
            &tctx,
            &params,
            &cancel,
            &setup,
        )
        .await
        .expect("prepare continue");
        assert!(prep2.plan.resumed);
        assert_eq!(prep2.plan.name, "w1-qa", "{call}");
    }
}

#[test]
fn template_process_allowlist_admits_job_tools_asymmetrically() {
    use crate::kernel::turn::setup::tool_allowed;
    let with_process: Vec<String> = vec!["codemode".into(), "process".into()];
    for name in ["job_list", "job_status", "job_kill", "process"] {
        assert!(
            tool_allowed(Some(&with_process), name),
            "process admits {name}"
        );
    }
    let only_status: Vec<String> = vec!["codemode".into(), "job_status".into()];
    assert!(tool_allowed(Some(&only_status), "job_status"));
    assert!(
        !tool_allowed(Some(&only_status), "process"),
        "single job_status does not widen to process"
    );
    assert!(!tool_allowed(Some(&only_status), "job_kill"));
    let all_three: Vec<String> = vec!["job_list".into(), "job_status".into(), "job_kill".into()];
    assert!(
        tool_allowed(Some(&all_three), "process"),
        "all three job_* admit the alias"
    );
    assert!(tool_allowed(None, "job_status"));
}

#[test]
fn worker_defs_include_job_tools_when_template_allows_process() {
    let allowed: Arc<[String]> = Arc::from(vec!["codemode".to_owned(), "process".to_owned()]);
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &Arc::from(agent::system_prompt()),
        Some(Arc::from("/work")),
        None,
        None,
        Some(allowed),
    );
    let names: Vec<String> = child.reachable_defs().into_iter().map(|d| d.name).collect();
    for name in ["job_list", "job_status", "job_kill", "process"] {
        assert!(
            names.iter().any(|n| n == name),
            "{name} in reachable defs: {names:?}"
        );
    }
}
