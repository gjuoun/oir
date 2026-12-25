use super::agent_support::child_id_from_spawn;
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
        ..params(10)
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
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_limits(
            &mut fx.store,
            &fx.sid,
            prompt,
            p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            Limits::default(),
            Subagents::On,
            &mut |_t: &str| {},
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
    let agent_args = serde_json::to_string(&json!({"task": "find x"})).unwrap();
    let responses = vec![
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &tool_call_sse("call_a", "agent", &agent_args),
        ),
        text_resp("CHILD REPORT"),
        text_resp("DONE"),
    ];
    let p = params_with(Some("BASE-WITH-SKILLS"), Some("ROOT-APPEND-MARKER"));
    let (fx, bodies, outcome) =
        run_with_params("append-root-child", responses, "delegate", &p).await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 3, "parent + child + parent requests");
    let root_expected = "BASE-WITH-SKILLS\n\nROOT-APPEND-MARKER";
    assert_eq!(
        system_of(&seen[0]),
        root_expected,
        "root request: base + append"
    );
    assert_eq!(
        system_of(&seen[1]),
        "BASE-WITH-SKILLS",
        "child request: base only, no append"
    );
    assert!(
        !seen[1].contains("ROOT-APPEND-MARKER"),
        "child never sees it"
    );
    assert_eq!(system_of(&seen[2]), root_expected, "second root request");
    drop(seen);
    let (child_id, _spawn) = child_id_from_spawn(&fx.store, &fx.sid);
    assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"]);
}

#[tokio::test]
async fn turn_root_system_prompt_unchanged_without_append() {
    let default = agent::system_prompt();
    for (tag, p, expected) in [
        ("append-none", params_with(None, None), default.clone()),
        (
            "append-default-base",
            params_with(None, Some("")),
            default.clone(),
        ),
        (
            "append-custom-base",
            params_with(Some("BASE-WITH-SKILLS"), None),
            "BASE-WITH-SKILLS".to_owned(),
        ),
    ] {
        let (_fx, bodies, _outcome) = run_with_params(tag, vec![text_resp("OK")], "hi", &p).await;
        let seen = bodies.lock().expect("bodies");
        assert_eq!(seen.len(), 1);
        assert_eq!(system_of(&seen[0]), expected, "{tag}: bytes unchanged");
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
    );
    assert_eq!(with_append.system.as_ref(), "BASE-WITH-SKILLS\n\nAPPEND");
    assert_eq!(with_append.base_system.as_ref(), "BASE-WITH-SKILLS");
    assert!(!Arc::ptr_eq(&with_append.system, &with_append.base_system));

    for empty in [None, Some(&Arc::<str>::from(""))] {
        let setup = TurnSetup::root(Limits::default(), Subagents::On, Some(&base), empty);
        assert!(
            Arc::ptr_eq(&setup.system, &setup.base_system),
            "empty append keeps the base Arc (bytes unchanged)"
        );
    }

    // A worker spawned from an appending root gets the base only.
    let child = TurnSetup::worker(
        None,
        1,
        Subagents::On,
        Limits::default(),
        &with_append.base_system,
    );
    assert!(Arc::ptr_eq(&child.system, &with_append.base_system));
    assert!(!child.system.contains("APPEND"));
}
