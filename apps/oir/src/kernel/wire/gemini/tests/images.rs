fn spec() -> crate::kernel::catalog::ModelSpec {
    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    ModelSpec {
        id: "gemini-2.5-pro".to_owned(),
        wire: WireApi::Gemini,
        base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
        credential: Credential::ApiKey("gemini".to_owned()),
        caps: ModelCaps::default(),
    }
}

#[test]
fn wire_gemini_tool_result_images_inline_data() {
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::gemini::build_request;

    let req = Request {
        model: "gemini-2.5-pro".to_owned(),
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
        max_tokens: 512,
    };
    let built = build_request(&spec(), "test-key", &req, &WireOptions::default()).expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("JSON");
    let contents = body["contents"].as_array().expect("contents");
    // contents[0] user text, [1] model functionCall, [2] user turn with
    // the two functionResponses followed by the inlineData part
    assert_eq!(contents.len(), 3, "{contents:?}");
    let parts = contents[2]["parts"].as_array().expect("parts");
    assert_eq!(parts.len(), 3, "{parts:?}");
    assert_eq!(
        parts[0]["functionResponse"]["name"],
        serde_json::json!("read")
    );
    assert_eq!(
        parts[0]["functionResponse"]["response"]["output"],
        serde_json::json!("[image/png image pic.png, 24 bytes, 2x1]")
    );
    // the image follows its functionResponse as inline data
    assert_eq!(
        parts[1]["inlineData"],
        serde_json::json!({"mimeType": "image/png", "data": "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"})
    );
    // a result without images adds no inlineData part
    assert_eq!(
        parts[2]["functionResponse"]["response"]["output"],
        serde_json::json!("plain text result")
    );
}

#[test]
fn wire_gemini_user_image_block_becomes_inline_data() {
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::gemini::build_request;

    let req = Request {
        model: "gemini-2.5-pro".to_owned(),
        system: None,
        messages: serde_json::json!([
            {"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBOR"}},
                {"type": "text", "text": "Describe this image."}
            ]}
        ]),
        tools: std::sync::Arc::default(),
        max_tokens: 512,
    };
    let built = build_request(&spec(), "test-key", &req, &WireOptions::default()).expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("JSON");
    let contents = body["contents"].as_array().expect("contents");
    assert_eq!(contents.len(), 1, "{contents:?}");
    let parts = contents[0]["parts"].as_array().expect("parts");
    assert_eq!(
        parts[0]["inlineData"],
        serde_json::json!({"mimeType": "image/png", "data": "iVBOR"})
    );
    assert_eq!(parts[1]["text"], serde_json::json!("Describe this image."));
}
