use serde_json::{Value, json};

use super::mock::{
    MockServer, TempTree, anthropic_text, completions_text, responses_text, run_oir,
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

    // Completions (magpie): effort, prompt_cache 1h, max_tokens.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","effort":"low","fast":true,"prompt_cache":"1h","max_tokens":99}"#,
    );
    let server = mock();
    let out = run_oir(&tree, &tree.work(), &server, &args);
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
        "magpie fast=None must not send service_tier: {body}"
    );

    // 5m: the cache key is sent without the retention field.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","effort":"low","prompt_cache":"5m"}"#,
    );
    let server = mock();
    let out = run_oir(&tree, &tree.work(), &server, &args);
    assert_ok(&out);
    let body = sent_body(&server);
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");

    // fast off + prompt_cache off: neither service_tier nor cache fields.
    tree.write(
        "cfg/config.json",
        r#"{"model":"group/flash","fast":false,"prompt_cache":"off"}"#,
    );
    let server = mock();
    let out = run_oir(&tree, &tree.work(), &server, &args);
    assert_ok(&out);
    let body = sent_body(&server);
    assert!(body.get("service_tier").is_none(), "{body}");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");

    // Responses (gpt-5): fast -> service_tier priority, reasoning effort, 1h cache.
    tree.write(
        "cfg/config.json",
        r#"{"model":"gpt-5","effort":"low","fast":true,"prompt_cache":"1h"}"#,
    );
    let server = mock();
    let out = run_oir(&tree, &tree.work(), &server, &args);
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

    // Anthropic (claude): effort, speed fast, 1h cache_control marker.
    tree.write(
        "cfg/config.json",
        r#"{"model":"claude-sonnet-4-5","effort":"low","fast":true,"prompt_cache":"1h"}"#,
    );
    let server = mock();
    let out = run_oir(&tree, &tree.work(), &server, &args);
    assert_ok(&out);
    let body = sent_body(&server);
    assert_eq!(body["output_config"], json!({"effort": "low"}), "{body}");
    assert_eq!(body["speed"], json!("fast"), "{body}");
    assert_eq!(
        body["system"][0]["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"}),
        "{body}"
    );
}
