use super::*;
fn params_with(base: Option<&str>, append: Option<&str>) -> TurnParams {
    TurnParams {
        system_prompt: base.map(Arc::from),
        append_system_prompt: append.map(Arc::from),
        ..params()
    }
}
async fn run_with_params(
    tag: &str,
    responses: Vec<Vec<u8>>,
    prompt: &str,
    p: &TurnParams,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    let mut fx = fixture(tag);
    let (base, bodies, server) = seq_mock(responses);
    let cancel = CancellationToken::new();
    let __a0 = &mut fx;
    let __a1 = prompt;
    let __a2 = base;
    let __a3 = &cancel;
    let __a4 = p;
    let __a5 = Limits::default();
    let __t = run_mcp_t(__a0, __a1, __a2, __a3, __a4, __a5, None, test_templates());
    let outcome = __t.await.expect("no hang").expect("turn ok");
    server.abort();
    (fx, bodies, outcome)
}
#[tokio::test]
async fn turn_root_system_prompt_gets_append_child_does_not() {
    let agent_args = json!({"task": "find x", "preset": "worker"}).to_string();
    let p = params_with(Some("BASE-WITH-SKILLS"), Some("ROOT-APPEND-MARKER"));
    let (fx, bodies, outcome) = run_routed_seq_full_impl(
        "append-root-child",
        "delegate",
        vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")],
        vec![tr("CHILD REPORT")],
        Limits::default(),
        &p,
        test_templates(),
        None,
        true,
        0,
        None,
    )
    .await;
    assert!((2..=3).contains(&outcome.steps));
    let seen = bodies.lock().expect("bodies");
    assert!(seen.len() >= 3);
    let child_req = child_body(&seen).expect("child request").clone();
    let base: Arc<str> = Arc::from("BASE-WITH-SKILLS");
    let __a0 = Limits::default();
    let __a1 = Subagents::On;
    let __a2 = Some(&base);
    let __a3 = Some(&Arc::from("ROOT-APPEND-MARKER"));
    let mut root_setup = TurnSetup::root(__a0, __a1, __a2, __a3, &fx.dir);
    root_setup.set_templates(test_templates(), true);
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &base;
    let __a4 = root_setup.cwd.clone();
    let __a5 = root_setup.project_context.clone();
    let child_setup = TurnSetup::worker(__a0, __a1, __a2, __a3, __a4, __a5, None, None);
    assert!(root_setup.system.contains("<codemode>"));
    let cwd_section = format!("<cwd>\n{}\n</cwd>", fx.dir.display());
    assert!(
        root_setup
            .system
            .ends_with(&format!("ROOT-APPEND-MARKER\n\n{cwd_section}"))
    );
    let sys = root_setup.system.as_ref();
    let at = |needle: &str| {
        sys.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    assert!(at("BASE-WITH-SKILLS") < at("<codemode>"));
    assert!(!sys.contains("<rules>"));
    assert!(at("</codemode>") < at("ROOT-APPEND-MARKER"));
    assert!(at("ROOT-APPEND-MARKER") < at("<cwd>"));
    assert!(
        child_setup
            .system
            .starts_with("BASE-WITH-SKILLS\n\n<codemode>")
    );
    assert!(child_setup.system.ends_with(&cwd_section));
    assert!(!child_setup.system.contains("<rules>"));
    assert_eq!(system_of(&seen[0]), root_setup.system.as_ref());
    assert!(system_of(&child_req).starts_with(&format!(
        "BASE-WITH-SKILLS\n\n<active_agent name=\"worker\"/>\n\n{}\n\n<codemode>",
        TEST_WORKER_PROMPT.trim()
    )));
    assert!(system_of(&child_req).ends_with(&cwd_section));
    lacks(&child_req, "ROOT-APPEND-MARKER");
    let parents_seen = parent_bodies(&seen);
    assert!(parents_seen.len() >= 2);
    assert_eq!(system_of(parents_seen[1]), root_setup.system.as_ref());
    drop(seen);
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"]);
}
#[tokio::test]
async fn turn_root_system_prompt_section_stable_without_append() {
    let default = agent::system_prompt();
    let custom_base: Arc<str> = Arc::from("BASE-WITH-SKILLS");
    let empty: Arc<str> = Arc::from("");
    for (tag, p, base, append) in [
        ("append-none", params_with(None, None), None, None),
        (
            "append-default-base",
            params_with(None, Some("")),
            None,
            Some(&empty),
        ),
        (
            "append-custom-base",
            params_with(Some("BASE-WITH-SKILLS"), None),
            Some(&custom_base),
            None,
        ),
    ] {
        set_case(tag);
        let (fx, bodies, _outcome) = run_with_params(tag, vec![tr("OK")], "hi", &p).await;
        let mut expected_setup =
            TurnSetup::root(Limits::default(), Subagents::On, base, append, &fx.dir);
        expected_setup.set_templates(test_templates(), true);
        let expected = expected_setup.system;
        if base.is_none() {
            assert!(expected.starts_with(&default));
        }
        assert!(expected.contains("<cwd>"));
        assert!(expected.contains("<codemode>"));
        let seen = bodies.lock().expect("bodies");
        assert_eq!(seen.len(), 1);
        assert_eq!(system_of(&seen[0]), expected.as_ref(), "{tag}");
    }
}
#[test]
fn turn_setup_root_composes_append_and_keeps_base_for_children() {
    let base: Arc<str> = Arc::from("BASE-WITH-SKILLS");
    let __a0 = Subagents::On;
    let __a1 = Some(&base);
    let __a2 = Some(&Arc::from("APPEND"));
    let with_append = TurnSetup::root(Limits::default(), __a0, __a1, __a2, Path::new("/work"));
    assert!(
        with_append
            .system
            .starts_with("BASE-WITH-SKILLS\n\n<codemode>")
    );
    assert!(
        with_append
            .system
            .ends_with("\n\nAPPEND\n\n<cwd>\n/work\n</cwd>")
    );
    let sys = with_append.system.as_ref();
    let at = |needle: &str| {
        sys.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    assert!(at("BASE-WITH-SKILLS") < at("<codemode>"));
    assert!(!sys.contains("<rules>"));
    assert!(at("</codemode>") < at("APPEND"));
    assert!(at("APPEND") < at("<cwd>"));
    assert_eq!(with_append.base_system.as_ref(), "BASE-WITH-SKILLS");
    assert!(!Arc::ptr_eq(&with_append.system, &with_append.base_system));
    let mut empty_systems = Vec::new();
    for empty in [None, Some(&Arc::<str>::from(""))] {
        let setup = TurnSetup::root(
            Limits::default(),
            Subagents::On,
            Some(&base),
            empty,
            Path::new("/work"),
        );
        assert_eq!(setup.base_system.as_ref(), "BASE-WITH-SKILLS");
        assert!(setup.system.starts_with("BASE-WITH-SKILLS\n\n<codemode>"));
        assert!(!Arc::ptr_eq(&setup.system, &setup.base_system));
        empty_systems.push(setup.system);
    }
    assert_eq!(empty_systems[0], empty_systems[1]);
    let child_pc: Arc<str> = Arc::from("<project_context>\nPC-MARKER\n</project_context>");
    let __a0 = 1;
    let __a1 = Subagents::On;
    let __a2 = Limits::default();
    let __a3 = &with_append.base_system;
    let __a4 = with_append.cwd.clone();
    let child = TurnSetup::worker(__a0, __a1, __a2, __a3, __a4, Some(child_pc), None, None);
    assert!(Arc::ptr_eq(&child.base_system, &with_append.base_system));
    assert!(child.system.starts_with("BASE-WITH-SKILLS\n\n<codemode>"));
    assert!(
        child
            .system
            .contains("<project_context>\nPC-MARKER\n</project_context>")
    );
    assert!(child.system.ends_with("\n\n<cwd>\n/work\n</cwd>"));
    assert!(!child.system.contains("<rules>"));
    assert!(!child.system.contains("APPEND"));
    assert!(!Arc::ptr_eq(&child.system, &with_append.base_system));
}
