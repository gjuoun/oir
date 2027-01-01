use super::mock::{TempTree, assert_cache_key, assert_three_markers, ok_mock, run_body};
use serde_json::{Value, json};
fn body_after(tree: &TempTree, cfg: &str, long: bool) -> Value {
    tree.write("cfg/config.json", cfg);
    let args = ["-p", "hi", "--output-format", "json"];
    let (env, remove): (&[(&str, &str)], &[&str]) = if long {
        (&[("PI_CACHE_RETENTION", "long")], &[])
    } else {
        (&[], &["PI_CACHE_RETENTION"])
    };
    run_body(ok_mock(), tree, &args, env, remove).1
}
#[test]
fn config_bind_wire_e2e() {
    let tree = TempTree::new("wire-e2e");
    // Completions (acme): effort, long retention via PI_CACHE_RETENTION=long.
    let __a0 = r#"{"model":"group/flash","effort":"low","fast":true,"max_tokens":99}"#;
    let body = body_after(&tree, __a0, true);
    assert_eq!(body["reasoning_effort"], json!("low"), "{body}");
    assert_cache_key(&body);
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
    assert_eq!(body["max_tokens"], json!(99), "{body}");
    let __a = body.get("service_tier").is_none();
    assert!(__a, "acme fast=None must not send service_tier: {body}");
    // Short + Auto on a custom base_url: no cache key, no retention field.
    let body = body_after(&tree, r#"{"model":"group/flash","effort":"low"}"#, false);
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    // Short + promptCacheKeyMode enabled: key sent, no retention field.
    let body = body_after(
        &tree,
        r#"{"model":"group/flash","effort":"low","models":{"group/flash":{"provider":"acme","compat":{"promptCacheKeyMode":"enabled"}}}}"#,
        false,
    );
    assert_cache_key(&body);
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    // Disabled at long retention: no key, retention still sent; fast off.
    let body = body_after(
        &tree,
        r#"{"model":"group/flash","fast":false,"models":{"group/flash":{"provider":"acme","compat":{"promptCacheKeyMode":"disabled"}}}}"#,
        true,
    );
    assert!(body.get("service_tier").is_none(), "{body}");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
    // Responses (gpt-5): fast tier, reasoning effort, long cache via env.
    let __a0 = r#"{"model":"gpt-5","effort":"low","fast":true}"#;
    let body = body_after(&tree, __a0, true);
    assert_eq!(body["reasoning"]["effort"], json!("low"), "{body}");
    assert_eq!(body["service_tier"], json!("priority"), "{body}");
    assert_cache_key(&body);
    assert_eq!(body["prompt_cache_retention"], json!("24h"), "{body}");
    // Anthropic (claude): effort, speed fast, long cache_control marker.
    let __a0 = r#"{"model":"claude-sonnet-4-5","effort":"low","fast":true}"#;
    let body = body_after(&tree, __a0, true);
    assert_eq!(body["output_config"], json!({"effort": "low"}), "{body}");
    assert_eq!(body["speed"], json!("fast"), "{body}");
    assert_three_markers(&body, &json!({"type": "ephemeral", "ttl": "1h"}));
}
