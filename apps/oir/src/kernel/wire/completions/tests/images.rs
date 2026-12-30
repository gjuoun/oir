use crate::kernel::wire::completions::build_request;

#[test]
fn wire_completions_tool_result_images_follow_up_user_message() {
    use crate::kernel::catalog::{Compat, Credential, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    let spec = ModelSpec {
        id: "group/flash".to_owned(),
        wire: WireApi::Completions,
        base_url: "http://x/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps {
            compat: Compat::default(),
            ..ModelCaps::default()
        },
    };
    let req = Request {
        model: "group/flash".to_owned(),
        system: None,
        messages: serde_json::json!([
            {"role": "user", "content": [{"type": "text", "text": "看这张图"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "read", "input": {"path": "pic.png"}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "[image/png image pic.png, 24 bytes, 2x1]",
                 "images": [{"media_type": "image/png", "data": "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]},
                {"type": "tool_result", "tool_use_id": "c2", "content": "plain text result"}
            ]},
        ]),
        tools: std::sync::Arc::default(),
        max_tokens: 256,
    };
    let built = build_request(&spec, "k", &req, &WireOptions::default()).expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
    let messages = body["messages"].as_array().expect("messages");
    // messages[0] user text, [1] assistant tool_calls, [2] tool c1,
    // [3] tool c2, [4] the media follow-up user message
    assert_eq!(messages[2]["role"], serde_json::json!("tool"));
    assert_eq!(messages[2]["tool_call_id"], serde_json::json!("c1"));
    assert_eq!(
        messages[2]["content"],
        serde_json::json!(
            "[image/png image pic.png, 24 bytes, 2x1]\n[1 image attached in the next message]"
        )
    );
    assert_eq!(
        messages[3]["content"],
        serde_json::json!("plain text result")
    );
    assert_eq!(messages[4]["role"], serde_json::json!("user"));
    let parts = messages[4]["content"].as_array().expect("media parts");
    assert_eq!(
        parts[0],
        serde_json::json!({"type": "text", "text": "Media returned by tool call c1:"})
    );
    assert_eq!(
        parts[1],
        serde_json::json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}})
    );
    assert_eq!(messages.len(), 5, "{messages:?}");
}

#[test]
fn wire_completions_user_image_block_becomes_image_url_part() {
    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    let spec = ModelSpec {
        id: "group/flash".to_owned(),
        wire: WireApi::Completions,
        base_url: "http://x/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps::default(),
    };
    let req = Request {
        model: "group/flash".to_owned(),
        system: None,
        messages: serde_json::json!([
            {"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBOR"}},
                {"type": "text", "text": "Describe this image."}
            ]}
        ]),
        tools: std::sync::Arc::default(),
        max_tokens: 256,
    };
    let built = build_request(&spec, "k", &req, &WireOptions::default()).expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
    let messages = body["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1, "{messages:?}");
    let parts = messages[0]["content"].as_array().expect("content parts");
    assert_eq!(
        parts[0],
        serde_json::json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBOR"}})
    );
    assert_eq!(
        parts[1],
        serde_json::json!({"type": "text", "text": "Describe this image."})
    );
}
