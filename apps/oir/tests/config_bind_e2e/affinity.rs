use super::mock::{
    MockServer, TempTree, assert_ok, child_request, delegate_run, ok_mock, parent_requests, run_env,
};
use serde_json::{Value, json};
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
fn assert_headers(server: &MockServer, names: &[&str]) -> String {
    let req = server.last_request();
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
const ALL_SESSION_HEADERS: &[&str] = &[
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];
#[test]
fn config_bind_session_affinity_headers_e2e() {
    let tree = TempTree::new("affinity-headers");
    let args = ["-p", "hi", "--output-format", "json"];
    // (case, model, switch on, present headers); every other session header absent.
    let __t3 = &["session_id", "x-client-request-id", "x-session-affinity"];
    let __t2 = &["x-session-affinity"];
    let __t1 = &["session-id", "x-client-request-id"];
    let __t0 = &["session-id", "x-client-request-id"];
    let cases: &[(&str, &str, bool, &[&str])] = &[
        ("completions", "group/flash", true, __t3),
        ("anthropic", "claude-sonnet-4-5", true, __t2),
        ("responses", "gpt-5", true, __t1),
        ("gemini-no-header", "gemini-2.5-pro", true, &[]),
        ("switch-off", "group/flash", false, &[]),
        ("responses-no-gate", "gpt-5", false, __t0),
    ];
    for (name, model, enabled, present) in cases {
        tree.write("cfg/config.json", &config(model, *enabled));
        let server = ok_mock();
        let out = run_env(&tree, &server, &args, &[], &["PI_CACHE_RETENTION"]);
        assert_ok(&out);
        if !present.is_empty() {
            assert_headers(&server, present);
        }
        let req = server.last_request();
        for header in ALL_SESSION_HEADERS {
            if !present.contains(header) {
                let __a = req.header(header);
                assert_eq!(__a, None, "{name}: unexpected header {header}");
            }
        }
        if *name == "switch-off" {
            // Header switch does not affect the body: auto/short sends no cache key.
            let body: Value = serde_json::from_str(&req.body).expect("json");
            assert!(body.get("prompt_cache_key").is_none(), "{name}: {body}");
        }
    }
}
#[test]
fn config_bind_session_affinity_subagent_reuses_parent_session_e2e() {
    let tree = TempTree::new("affinity-subagent");
    tree.write("cfg/config.json", &config("group/flash", true));
    super::mock::write_worker(&tree);
    let __a0 = &tree;
    let __a1 = "CHILD REPORT";
    let __a2 = "call_a";
    let __a3 = json!({"preset": "worker", "task": "find x"});
    let (_out, reqs) = delegate_run(__a0, __a1, __a2, __a3, "FINAL", "delegate");
    let parents = parent_requests(&reqs);
    let __c1 = parents.first().expect("parent request");
    let __c2 = __c1.header("x-session-affinity");
    let parent = __c2.expect("parent session header");
    let child_req = child_request(&reqs);
    let __c1 = child_req.header("x-session-affinity");
    let child = __c1.expect("child session header");
    assert_ne!(parent, "");
    assert_eq!(parent, child, "child reuses the parent session id");
    assert_eq!(
        child_req.header("session_id").as_deref(),
        Some(parent.as_str())
    );
    assert!(
        parents
            .iter()
            .skip(1)
            .any(|r| r.header("x-session-affinity").as_deref() == Some(parent.as_str()))
    );
}
