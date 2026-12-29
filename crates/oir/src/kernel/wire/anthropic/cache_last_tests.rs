//! Anthropic cache_control on the last message's last block
//! (OIR-183 follow-up): tool_result and image last blocks are marked,
//! earlier blocks/messages are not, and an assistant-last message is
//! never marked.

use serde_json::{Value, json};

use super::build_request;
use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::WireOptions;

fn body(messages: Value) -> Value {
    let spec = ModelSpec {
        id: "claude-sonnet-4-5".to_owned(),
        wire: WireApi::Anthropic,
        base_url: "https://api.anthropic.com/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps::default(),
    };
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
fn cache_control_on_last_tool_result_block_only() {
    let body = body(json!([
        {"role": "user", "content": [{"type": "text", "text": "hi"}]},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "read", "input": {}}]},
        {"role": "user", "content": [
            {"type": "text", "text": "result:"},
            {"type": "tool_result", "tool_use_id": "toolu_1", "content": "done"},
        ]},
    ]));
    let last = body["messages"][2]["content"].as_array().expect("blocks");
    assert!(last[0].get("cache_control").is_none(), "{last:?}");
    assert_eq!(last[1]["cache_control"], marker());
    assert!(
        body["messages"][0]["content"][0]
            .get("cache_control")
            .is_none(),
        "earlier message unmarked: {body}"
    );
}

#[test]
fn cache_control_on_last_image_block_only() {
    let body = body(json!([
        {"role": "user", "content": [
            {"type": "text", "text": "look"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AA"}},
        ]},
    ]));
    let blocks = body["messages"][0]["content"].as_array().expect("blocks");
    assert!(blocks[0].get("cache_control").is_none(), "{blocks:?}");
    assert_eq!(blocks[1]["cache_control"], marker());
}

#[test]
fn cache_control_absent_when_assistant_is_last() {
    let body = body(json!([
        {"role": "user", "content": [{"type": "text", "text": "hi"}]},
        {"role": "assistant", "content": [{"type": "text", "text": "answer"}]},
    ]));
    for msg in body["messages"].as_array().expect("messages") {
        for block in msg["content"].as_array().expect("blocks") {
            assert!(block.get("cache_control").is_none(), "unmarked: {block}");
        }
    }
}
