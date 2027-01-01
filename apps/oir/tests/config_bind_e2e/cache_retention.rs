use super::mock::{TempTree, assert_cache_key, assert_ok, ok_mock, run_body, run_env, sent_body};
use serde_json::json;
#[test]
fn config_bind_openai_host_auto_short_sends_key_e2e() {
    let tree = TempTree::new("openai-host-auto");
    let args = ["-p", "hi", "--output-format", "json"];
    let server = ok_mock();
    let base_url = format!("{}/api.openai.com/v1", server.base_url());
    tree.write(
        "cfg/config.json",
        &json!({
            "model": "group/flash",
            "providers": {"oaihost": {"api": "openai-compatible", "base_url": base_url, "api_key": "test-key"}},
            "models": {"group/flash": {"provider": "oaihost"}}
        })
        .to_string(),
    );
    let out = run_env(&tree, &server, &args, &[], &["PI_CACHE_RETENTION"]);
    assert_ok(&out);
    let body = sent_body(&server);
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "api.openai.com + auto at short sends key: {body}"
    );
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    let req = server.last_request();
    assert_eq!(req.header("session_id"), None, "{:?}", req.headers);
}
#[test]
fn config_bind_cache_retention_markers_and_responses_no_gate_e2e() {
    let tree = TempTree::new("cache-retention-e2e");
    let args = ["-p", "hi", "--output-format", "json"];
    for (name, cfg, env, marker) in [
        (
            "anthropic-short",
            r#"{"model":"claude-sonnet-4-5"}"#,
            &[][..],
            json!({"type": "ephemeral"}),
        ),
        (
            "anthropic-long",
            r#"{"model":"claude-sonnet-4-5"}"#,
            &[("PI_CACHE_RETENTION", "long")][..],
            json!({"type": "ephemeral", "ttl": "1h"}),
        ),
    ] {
        tree.write("cfg/config.json", cfg);
        let remove: &[&str] = if env.is_empty() {
            &["PI_CACHE_RETENTION"]
        } else {
            &[]
        };
        let (_server, body) = run_body(ok_mock(), &tree, &args, env, remove);
        let tools = body["tools"].as_array().expect("tools sent");
        let messages = body["messages"].as_array().expect("messages");
        let __c1 = messages.last().expect("last message")["content"].as_array();
        let last_blocks = __c1.expect("last message blocks");
        for (where_, got) in [
            ("system", &body["system"][0]["cache_control"]),
            ("tool", &tools.last().expect("last tool")["cache_control"]),
            (
                "message",
                &last_blocks.last().expect("last block")["cache_control"],
            ),
        ] {
            assert_eq!(got, &marker, "{name} {where_}: {body}");
        }
        assert_eq!(
            body.to_string().matches("cache_control").count(),
            3,
            "{name}: exactly system+tool+message markers: {body}"
        );
    }
    // Responses with sendSessionAffinityHeaders absent: no boolean gate.
    tree.write("cfg/config.json", r#"{"model":"gpt-5"}"#);
    let server = ok_mock();
    let out = run_env(&tree, &server, &args, &[], &["PI_CACHE_RETENTION"]);
    assert_ok(&out);
    let req = server.last_request();
    let sid = req.header("session-id").expect("session-id header");
    assert_ne!(sid, "");
    assert_eq!(
        req.header("x-client-request-id").as_deref(),
        Some(sid.as_str())
    );
    let body = sent_body(&server);
    assert_cache_key(&body);
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    // Responses disabled mode at long: no key, retention still sent.
    tree.write(
        "cfg/config.json",
        r#"{"model":"gpt-5","models":{"gpt-5":{"provider":"openai","compat":{"promptCacheKeyMode":"disabled"}}}}"#,
    );
    let __a0 = ok_mock();
    let (_server, body) = run_body(__a0, &tree, &args, &[("PI_CACHE_RETENTION", "long")], &[]);
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
}
