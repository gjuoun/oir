use super::*;
#[test]
fn worker_reachable_defs_filtered_by_template_tools() {
    let catalog = vec![
        mcp_def("slim", "call", "Call"),
        mcp_def("slim", "tools_search", "Search"),
    ];
    let sup = Arc::new(Supervisor::with_catalog_for_test(catalog));
    let allowed: Arc<[String]> = Arc::from(vec![
        "codemode".to_owned(),
        "read".to_owned(),
        "bash".to_owned(),
        "mcp__slim__call".to_owned(),
    ]);
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &Arc::from(agent::system_prompt());
    let __a4 = Some(Arc::from("/work"));
    let __a5 = Some(Arc::from("<project_context>\nAGENTS\n</project_context>"));
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, __a4, __a5, Some(sup), Some(allowed));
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
    let spawn_args = json!({"preset": "worker", "task": "try write"}).to_string();
    let cm_script = format!(
        "const r = await tools.write({{ path: {:?}, content: 'nope' }}); return r;",
        target.to_string_lossy()
    );
    let edit_args = json!({"path":target.to_string_lossy(),"edits":[{"old_string":"orig","new_string":"nope"}]})
    .to_string();
    let parents_seq = Arc::new(vec![
        tc("call_spawn", "agent_prompt", &spawn_args),
        tr("PARENT DONE"),
    ]);
    let children_seq = Arc::new(vec![
        codemode_sse("call_cm", &cm_script),
        tc("call_direct", "edit", &edit_args),
        tr("RESTRICTED DONE"),
    ]);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, bodies, server) = start_mock_async({
        let (parent_n, child_n) = (parent_n.clone(), child_n.clone());
        let (parents_seq, children_seq) = (parents_seq.clone(), children_seq.clone());
        move |body: String| {
            let (parent_n, child_n) = (parent_n.clone(), child_n.clone());
            let (parents_seq, children_seq) = (parents_seq.clone(), children_seq.clone());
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
    let outcome = run_mcp_t(
        &mut fx,
        "delegate restricted",
        base.clone(),
        &cancel,
        &params(),
        Limits::default(),
        None,
        templates.clone(),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    let __a0 = &mut fx;
    let __a1 = &cancel;
    let __a2 = templates;
    continue_after_settle(__a0, base, __a1, Limits::default(), &params(), __a2, None).await;
    server.abort();
    assert!((2..=3).contains(&outcome.steps));
    let __h1 = std::fs::read_to_string(&target).expect("target unchanged");
    assert_eq!(__h1, "orig");
    let seen = bodies.lock().expect("bodies");
    assert!((6..=7).contains(&seen.len()));
    let child_req = child_body(&seen).expect("child request");
    let __c1 = seen.iter().filter(|b| b.contains("<active_agent"));
    let child_reqs: Vec<&String> = __c1.collect();
    has(child_req, "PROJECT-RULE-MARKER");
    assert!(child_req.contains(r#"<active_agent name=\"worker\"/>"#));
    assert!(child_reqs.len() >= 3);
    has(
        child_reqs[1],
        "tool 'write' is not allowed for this subagent",
    );
    has(
        child_reqs[2],
        "tool 'edit' is not allowed for this subagent",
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
    let bad = json!({"preset": "worker", "task": "x", "name": "a b"});
    let __a0 = &mut fx.store;
    let __a1 = &fx.sid;
    let __a2 = "call_bad";
    let __a3 = subagent::PROMPT_NAME;
    let __a4 = &params;
    let __t = prepare_agent_call(__a0, __a1, __a2, __a3, &bad, &tctx, __a4, &cancel, &setup);
    let err = __t.await.map(|_| ()).unwrap_err();
    has(&err, "name must match");
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 0);
    let first = json!({"preset": "worker", "task": "first", "name": "w1-qa"});
    let __g0 = prep_fx(&mut fx, "call_1", &first, &tctx, &params, &cancel, &setup).await;
    let prep = __g0.expect("prepare first");
    assert_eq!(prep.plan.name, "w1-qa");
    let job_id = prep.plan.job_id.clone();
    for (call, extra) in [("call_2", json!({})), ("call_3", json!({"name": "other"}))] {
        set_case(call);
        let mut input = json!({"task": "again", "job_id": job_id});
        let __c1 = input.as_object_mut();
        __c1.unwrap().extend(extra.as_object().unwrap().clone());
        let __g0 = prep_fx(&mut fx, call, &input, &tctx, &params, &cancel, &setup).await;
        let prep2 = __g0.expect("prepare continue");
        assert!(prep2.plan.resumed);
        assert_eq!(prep2.plan.name, "w1-qa", "{call}");
    }
}
#[test]
fn template_allowlist_admits_job_tools_exactly() {
    use crate::kernel::turn::setup::tool_allowed;
    let only_status: Vec<String> = vec!["codemode".into(), "job_status".into()];
    assert!(tool_allowed(Some(&only_status), "job_status"));
    assert!(tool_allowed(Some(&only_status), "codemode"));
    for name in ["job_list", "job_kill", "bash", "unknown"] {
        assert!(!tool_allowed(Some(&only_status), name), "{name}");
    }
    let all_three: Vec<String> = vec!["job_list".into(), "job_status".into(), "job_kill".into()];
    for name in ["job_list", "job_status", "job_kill"] {
        assert!(tool_allowed(Some(&all_three), name), "{name}");
    }
    for name in ["bash", "unknown"] {
        assert!(!tool_allowed(Some(&all_three), name), "{name}");
    }
    assert!(tool_allowed(None, "job_status"));
    assert!(tool_allowed(None, "job_list"));
    assert!(tool_allowed(None, "job_kill"));
}
#[test]
fn worker_defs_include_job_tools_when_template_lists_them() {
    let make_child = |allowed_vec: Vec<String>| {
        let allowed: Arc<[String]> = Arc::from(allowed_vec);
        let base: Arc<str> = Arc::from(agent::system_prompt());
        TurnSetup::worker(
            1,
            Subagents::On,
            Limits::default(),
            &base,
            Some(Arc::from("/work")),
            None,
            None,
            Some(allowed),
        )
    };
    let child = make_child(vec![
        "codemode".to_owned(),
        "job_list".to_owned(),
        "job_status".to_owned(),
        "job_kill".to_owned(),
    ]);
    let names: Vec<String> = child.reachable_defs().into_iter().map(|d| d.name).collect();
    assert_eq!(
        names,
        ["job_list", "job_status", "job_kill", "codemode"]
            .map(String::from)
            .to_vec()
    );
    let single = make_child(vec!["codemode".to_owned(), "job_status".to_owned()]);
    let single_names: Vec<String> = single
        .reachable_defs()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(
        single_names,
        vec!["job_status".to_owned(), "codemode".to_owned()]
    );
}
