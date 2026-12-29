use serde_json::{Value, json};

use super::mock::{
    MockServer, TempTree, anthropic_text, completions_text, completions_tool_call, gemini_text,
    responses_text, run_oir, run_oir_with,
};

fn mock() -> MockServer {
    MockServer::start(|_, path, _| {
        if path.ends_with("/responses") {
            responses_text("ok")
        } else if path.ends_with("/messages") {
            anthropic_text("ok")
        } else if path.contains("streamGenerateContent") {
            gemini_text("ok")
        } else {
            completions_text("ok")
        }
    })
}

fn config(model: &str, enabled: bool) -> String {
    let compat = if enabled {
        json!({"sendSessionAffinityHeaders": true})
    } else {
        json!({})
    };
    json!({
        "model": model,
        "models": {
            "group/flash": {"provider": "acme", "compat": compat.clone()},
            "gpt-5": {"provider": "openai", "compat": compat.clone()},
            "claude-sonnet-4-5": {"provider": "anthropic", "compat": compat.clone()},
            "gemini-2.5-pro": {"provider": "gemini", "compat": compat}
        }
    })
    .to_string()
}

fn assert_ok(out: &super::mock::RunOutcome) {
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
}

fn last_request(server: &MockServer) -> super::mock::Captured {
    server.requests().last().cloned().expect("a request")
}

fn assert_headers(server: &MockServer, names: &[&str]) -> String {
    let req = last_request(server);
    let mut sid: Option<String> = None;
    for name in names {
        let value = req
            .header(name)
            .unwrap_or_else(|| panic!("missing header {name}: {:?}", req.headers));
        assert!(!value.is_empty(), "empty header {name}");
        match &sid {
            Some(prev) => assert_eq!(&value, prev, "header {name} differs"),
            None => sid = Some(value),
        }
    }
    sid.expect("at least one header name")
}

fn assert_no_session_headers(server: &MockServer) {
    let req = last_request(server);
    for name in [
        "session_id",
        "session-id",
        "x-client-request-id",
        "x-session-affinity",
        "x-session-id",
    ] {
        assert_eq!(req.header(name), None, "unexpected header {name}");
    }
}

#[test]
fn config_bind_session_affinity_headers_e2e() {
    let tree = TempTree::new("affinity-headers");
    let args = ["-p", "hi", "--output-format", "json"];

    // Completions: session_id + x-client-request-id + x-session-affinity.
    tree.write("cfg/config.json", &config("group/flash", true));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_headers(
        &server,
        &["session_id", "x-client-request-id", "x-session-affinity"],
    );

    // Anthropic: x-session-affinity only.
    tree.write("cfg/config.json", &config("claude-sonnet-4-5", true));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_headers(&server, &["x-session-affinity"]);
    let req = last_request(&server);
    assert_eq!(req.header("session_id"), None);
    assert_eq!(req.header("x-client-request-id"), None);

    // Responses: session-id + x-client-request-id.
    tree.write("cfg/config.json", &config("gpt-5", true));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_headers(&server, &["session-id", "x-client-request-id"]);
    let req = last_request(&server);
    assert_eq!(req.header("session_id"), None);
    assert_eq!(req.header("x-session-affinity"), None);

    // Gemini: no session header even with the switch on.
    tree.write("cfg/config.json", &config("gemini-2.5-pro", true));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_no_session_headers(&server);

    // Switch off: no session header on any wire.
    tree.write("cfg/config.json", &config("group/flash", false));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_no_session_headers(&server);

    // Body: Auto mode on a custom base_url at short retention sends no
    // prompt_cache_key (the header switch does not affect the body).
    let body: Value = serde_json::from_str(&last_request(&server).body).expect("json");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");

    // Responses has no boolean gate: switch off still sends affinity headers.
    tree.write("cfg/config.json", &config("gpt-5", false));
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    assert_headers(&server, &["session-id", "x-client-request-id"]);
    let req = last_request(&server);
    assert_eq!(req.header("x-session-id"), None);
    assert_eq!(req.header("session_id"), None);
}

#[test]
fn config_bind_session_affinity_subagent_reuses_parent_session_e2e() {
    let tree = TempTree::new("affinity-subagent");
    tree.write("cfg/config.json", &config("group/flash", true));
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
    let parent_n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = MockServer::start({
        let parent_n = parent_n.clone();
        move |_, _, body| {
            if body.contains("<active_agent") {
                completions_text("CHILD REPORT")
            } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                completions_tool_call(
                    "call_a",
                    "agent_prompt",
                    &json!({"preset": "worker", "task": "find x"}),
                )
            } else {
                completions_text("FINAL")
            }
        }
    });
    let out = run_oir(
        &tree,
        &tree.work(),
        &server,
        &["-p", "delegate", "--output-format", "json"],
    );
    assert_ok(&out);
    let reqs = server.requests();
    assert!(reqs.len() >= 3, "parent+child+parent requests");
    let parent_req = reqs
        .iter()
        .find(|r| !r.body.contains("<active_agent"))
        .expect("parent request");
    let child_req = reqs
        .iter()
        .find(|r| r.body.contains("<active_agent"))
        .expect("child request");
    let parent = parent_req
        .header("x-session-affinity")
        .expect("parent session header");
    let child = child_req
        .header("x-session-affinity")
        .expect("child session header");
    assert_ne!(parent, "");
    assert_eq!(parent, child, "child reuses the parent session id");
    assert_eq!(
        child_req.header("session_id").as_deref(),
        Some(parent.as_str())
    );
    assert!(
        reqs.iter()
            .filter(|r| !r.body.contains("<active_agent"))
            .skip(1)
            .any(|r| r.header("x-session-affinity").as_deref() == Some(parent.as_str()))
    );
}
