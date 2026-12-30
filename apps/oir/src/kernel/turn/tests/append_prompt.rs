use super::agent_support::{
    TEST_WORKER_PROMPT, child_body, job_id_from_spawn, parent_bodies, run_routed_seq_full_impl,
    test_templates,
};
use super::*;

/// The system message (`system` or `developer` role) of a captured
/// completions request (headers + JSON body).
fn system_of(request: &str) -> String {
    let body = request
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or(request)
        .trim_start();
    let v: serde_json::Value = serde_json::from_str(body).expect("request json");
    v["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| matches!(m["role"].as_str(), Some("system" | "developer")))
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .expect("system message")
}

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
    let responses = Arc::new(responses);
    let (base, bodies, server) = start_mock(move |n| {
        let idx = (n - 1).min(responses.len() - 1);
        responses[idx].clone()
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            prompt,
            p,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            test_templates(),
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
    server.abort();
    (fx, bodies, outcome)
}

fn text_resp(text: &str) -> Vec<u8> {
    http_response(
        "200 OK",
        "content-type: text/event-stream\r\n",
        &text_sse(text),
    )
}

#[tokio::test]
async fn turn_root_system_prompt_gets_append_child_does_not() {
    let agent_args = serde_json::to_string(&json!({"task": "find x", "preset": "worker"})).unwrap();
    let p = params_with(Some("BASE-WITH-SKILLS"), Some("ROOT-APPEND-MARKER"));
    let (fx, bodies, outcome) = run_routed_seq_full_impl(
        "append-root-child",
        "delegate",
        vec![
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &tool_call_sse("call_a", "agent_prompt", &agent_args),
            ),
            text_resp("DONE"),
        ],
        vec![text_resp("CHILD REPORT")],
        Limits::default(),
        &p,
        test_templates(),
        None,
        true,
    )
    .await;
    assert!((2..=3).contains(&outcome.steps), "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert!(seen.len() >= 3, "parent + child + parent requests");
    let child_req = child_body(&seen).expect("child request").clone();
    let base: Arc<str> = Arc::from("BASE-WITH-SKILLS");
    let mut root_setup = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        Some(&base),
        Some(&Arc::from("ROOT-APPEND-MARKER")),
        &fx.dir,
    );
    root_setup.set_templates(test_templates(), true);
    let child_setup = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &base,
        root_setup.cwd.clone(),
        root_setup.project_context.clone(),
        None,
        None,
    );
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
    assert_eq!(
        system_of(&seen[0]),
        root_setup.system.as_ref(),
        "root request: base + section + append"
    );
    assert!(
        system_of(&child_req).starts_with(&format!(
            "BASE-WITH-SKILLS\n\n<active_agent name=\"worker\"/>\n\n{}\n\n<codemode>",
            TEST_WORKER_PROMPT.trim()
        )),
        "child request: base + active_agent tag + worker body + codemode, no append"
    );
    assert!(
        system_of(&child_req).ends_with(&cwd_section),
        "child inherits <cwd>"
    );
    assert!(
        !child_req.contains("ROOT-APPEND-MARKER"),
        "child never sees it"
    );
    let parents_seen = parent_bodies(&seen);
    assert!(parents_seen.len() >= 2, "second root request exists");
    assert_eq!(
        system_of(parents_seen[1]),
        root_setup.system.as_ref(),
        "second root request"
    );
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
        let (fx, bodies, _outcome) = run_with_params(tag, vec![text_resp("OK")], "hi", &p).await;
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
        assert_eq!(
            system_of(&seen[0]),
            expected.as_ref(),
            "{tag}: base + section bytes"
        );
    }
}

#[test]
fn turn_setup_root_composes_append_and_keeps_base_for_children() {
    let base: Arc<str> = Arc::from("BASE-WITH-SKILLS");
    let with_append = TurnSetup::root(
        Limits::default(),
        Subagents::On,
        Some(&base),
        Some(&Arc::from("APPEND")),
        Path::new("/work"),
    );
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
    assert_eq!(
        empty_systems[0], empty_systems[1],
        "None and empty append render the same bytes"
    );

    // A worker inherits <project_context> and <cwd>, never append.
    let child_pc: Arc<str> = Arc::from("<project_context>\nPC-MARKER\n</project_context>");
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &with_append.base_system,
        with_append.cwd.clone(),
        Some(child_pc),
        None,
        None,
    );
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
