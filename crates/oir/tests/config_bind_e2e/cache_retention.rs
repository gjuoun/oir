use serde_json::{Value, json};

use super::mock::{
    MockServer, TempTree, anthropic_text, completions_text, responses_text, run_oir_with,
};

fn mock() -> MockServer {
    MockServer::start(|_, path, _| {
        if path.ends_with("/responses") {
            responses_text("ok")
        } else if path.ends_with("/messages") {
            anthropic_text("ok")
        } else {
            completions_text("ok")
        }
    })
}

fn assert_ok(out: &super::mock::RunOutcome) {
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
}

fn sent_body(server: &MockServer) -> Value {
    let body = server.last_body().expect("request body");
    serde_json::from_str(&body).expect("request JSON")
}

fn assert_three_markers(body: &Value, marker: &Value) {
    assert_eq!(body["system"][0]["cache_control"], *marker, "{body}");
    let tools = body["tools"].as_array().expect("tools sent");
    assert_eq!(
        tools.last().expect("last tool")["cache_control"],
        *marker,
        "{body}"
    );
    let messages = body["messages"].as_array().expect("messages");
    let last_blocks = messages.last().expect("last message")["content"]
        .as_array()
        .expect("last message blocks");
    assert_eq!(
        last_blocks.last().expect("last block")["cache_control"],
        *marker,
        "{body}"
    );
    assert_eq!(
        body.to_string().matches("cache_control").count(),
        3,
        "exactly system+tool+message markers: {body}"
    );
    assert!(body.get("cache_control").is_none(), "no top-level: {body}");
}

#[test]
fn config_bind_openai_host_auto_short_sends_key_e2e() {
    let tree = TempTree::new("openai-host-auto");
    let args = ["-p", "hi", "--output-format", "json"];
    let server = mock();
    // Custom (non-default) provider whose base_url contains
    // api.openai.com as a path segment, so write_default_config does
    // not rewrite it to the mock URL: Auto mode then sends the key
    // even at short retention.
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
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[],
        &["PI_CACHE_RETENTION"],
    );
    assert_ok(&out);
    let body = sent_body(&server);
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "api.openai.com + auto at short sends key: {body}"
    );
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    // Gate absent (default false): completions sends no session headers.
    let req = server.requests().last().cloned().expect("request");
    assert_eq!(req.header("session_id"), None, "{:?}", req.headers);
}

#[test]
fn config_bind_cache_retention_markers_and_responses_no_gate_e2e() {
    let tree = TempTree::new("cache-retention-e2e");
    let args = ["-p", "hi", "--output-format", "json"];

    // Anthropic short (env unset): three markers, no ttl.
    tree.write("cfg/config.json", r#"{"model":"claude-sonnet-4-5"}"#);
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
    assert_three_markers(&sent_body(&server), &json!({"type": "ephemeral"}));

    // Anthropic long (env map): three markers with ttl 1h.
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[("PI_CACHE_RETENTION", "long")],
        &[],
    );
    assert_ok(&out);
    assert_three_markers(
        &sent_body(&server),
        &json!({"type": "ephemeral", "ttl": "1h"}),
    );

    // Responses with sendSessionAffinityHeaders absent: no boolean
    // gate, headers sent; auto mode sends the key at short, no "24h".
    tree.write("cfg/config.json", r#"{"model":"gpt-5"}"#);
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
    let req = server.requests().last().cloned().expect("request");
    let sid = req.header("session-id").expect("session-id header");
    assert_ne!(sid, "");
    assert_eq!(
        req.header("x-client-request-id").as_deref(),
        Some(sid.as_str())
    );
    let body = sent_body(&server);
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");

    // Responses disabled mode at long: no key, retention still sent.
    tree.write(
        "cfg/config.json",
        r#"{"model":"gpt-5","models":{"gpt-5":{"provider":"openai","compat":{"promptCacheKeyMode":"disabled"}}}}"#,
    );
    let server = mock();
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &args,
        &[("PI_CACHE_RETENTION", "long")],
        &[],
    );
    assert_ok(&out);
    let body = sent_body(&server);
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
}
