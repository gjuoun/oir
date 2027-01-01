use super::build_request;
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::WireOptions;
use serde_json::{Value, json};
fn body(messages: Value) -> Value {
    let spec = crate::kernel::mcp::tests::fixtures::anthropic_spec();
    let req = Request {
        model: "claude-sonnet-4-5".to_owned(),
        system: None,
        messages,
        tools: std::sync::Arc::default(),
        max_tokens: 128,
    };
    let opts = WireOptions {
        cache_retention: CacheRetention::Long,
        ..WireOptions::default()
    };
    let built = build_request(&spec, "k", &req, &opts).expect("builds");
    serde_json::from_slice(&built.body).expect("json body")
}
fn marker() -> Value {
    json!({"type": "ephemeral", "ttl": "1h"})
}
#[test]
fn cache_control_markers_on_last_block_only() {
    let b = body(
        json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}, {"role":
    "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "read", "input": {}}]},
    {"role": "user", "content": [{"type": "text", "text": "result:"}, {"type": "tool_result",
    "tool_use_id": "toolu_1", "content": "done"},]},]),
    );
    let last = b["messages"][2]["content"].as_array().expect("blocks");
    assert!(last[0].get("cache_control").is_none(), "{last:?}");
    assert_eq!(last[1]["cache_control"], marker());
    assert!(
        b["messages"][0]["content"][0]
            .get("cache_control")
            .is_none(),
        "earlier message unmarked: {b}"
    );
    let b = body(
        json!([{"role": "user", "content": [{"type": "text", "text": "look"}, {"type":
    "image", "source": {"type": "base64", "media_type": "image/png", "data": "AA"}},]},]),
    );
    let blocks = b["messages"][0]["content"].as_array().expect("blocks");
    assert!(blocks[0].get("cache_control").is_none(), "{blocks:?}");
    assert_eq!(blocks[1]["cache_control"], marker());
    let b = body(
        json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}, {"role":
    "assistant", "content": [{"type": "text", "text": "answer"}]},]),
    );
    for msg in b["messages"].as_array().expect("messages") {
        for block in msg["content"].as_array().expect("blocks") {
            assert!(block.get("cache_control").is_none(), "unmarked: {block}");
        }
    }
}
