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

fn sent_body(server: &MockServer) -> Value {
    let body = server.last_body().expect("request body");
    serde_json::from_str(&body).expect("request JSON")
}

fn assert_ok(out: &super::mock::RunOutcome) {
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
}

#[test]
fn config_bind_wire_e2e() {
    let tree = TempTree::new("wire-e2e");
    let args = ["-p", "hi", "--output-format", "json"];

    // Completions (acme): effort, long retention via PI_CACHE_RETENTION=long.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","effort":"low","fast":true,"max_tokens":99}"#,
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
    assert_eq!(body["reasoning_effort"], json!("low"), "{body}");
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
    assert_eq!(body["max_tokens"], json!(99), "{body}");
    assert!(
        body.get("service_tier").is_none(),
        "acme fast=None must not send service_tier: {body}"
    );

    // Short + Auto on a custom base_url: no cache key, no retention field.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","effort":"low"}"#,
    );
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
    let body = sent_body(&server);
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");

    // Short + promptCacheKeyMode enabled: key sent, no retention field.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","effort":"low","models":{"group/flash":{"provider":"acme","compat":{"promptCacheKeyMode":"enabled"}}}}"#,
    );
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
    let body = sent_body(&server);
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");

    // Disabled at long retention: no key, retention still sent; fast off.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","fast":false,"models":{"group/flash":{"provider":"acme","compat":{"promptCacheKeyMode":"disabled"}}}}"#,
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
    assert!(body.get("service_tier").is_none(), "{body}");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");

    // Responses (gpt-5): fast tier, reasoning effort, long cache via env.
    tree.write(
        "cfg/config.json",
        r#"{"model":"gpt-5","effort":"low","fast":true}"#,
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
    assert_eq!(body["reasoning"]["effort"], json!("low"), "{body}");
    assert_eq!(body["service_tier"], json!("priority"), "{body}");
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");

    // Anthropic (claude): effort, speed fast, long cache_control marker.
    tree.write(
        "cfg/config.json",
        r#"{"model":"claude-sonnet-4-5","effort":"low","fast":true}"#,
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
    assert_eq!(body["output_config"], json!({"effort": "low"}), "{body}");
    assert_eq!(body["speed"], json!("fast"), "{body}");
    assert_eq!(
        body["system"][0]["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"}),
        "{body}"
    );
    assert!(
        body.get("cache_control").is_none(),
        "no top-level marker: {body}"
    );
    // Three markers total: system + last tool + last message.
    assert_eq!(
        body["tools"]
            .as_array()
            .and_then(|t| t.last())
            .expect("tools")["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"}),
        "{body}"
    );
    let last_blocks = body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .expect("last message")["content"]
        .as_array()
        .expect("last message blocks");
    assert_eq!(
        last_blocks.last().expect("last block")["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"}),
        "{body}"
    );
    assert_eq!(
        body.to_string().matches("cache_control").count(),
        3,
        "system+tool+message markers only: {body}"
    );
}
