fn spec() -> crate::kernel::catalog::ModelSpec {
    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    ModelSpec {
        id: "gpt-5".to_owned(),
        wire: WireApi::Responses,
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("openai".to_owned()),
        caps: ModelCaps::default(),
    }
}

#[test]
fn wire_responses_tool_result_images_in_output_parts() {
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::responses::build_request;

    let req = Request {
        model: "gpt-5".to_owned(),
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
    let input = body["input"].as_array().expect("input array");
    assert_eq!(input[1]["type"], serde_json::json!("function_call"));
    // the image-carrying result: output becomes a parts list
    assert_eq!(input[2]["type"], serde_json::json!("function_call_output"));
    assert_eq!(input[2]["call_id"], serde_json::json!("c1"));
    let parts = input[2]["output"].as_array().expect("output parts");
    assert_eq!(
        parts[0],
        serde_json::json!({"type": "input_text", "text": "[image/png image pic.png, 24 bytes, 2x1]"})
    );
    assert_eq!(
        parts[1],
        serde_json::json!({"type": "input_image", "image_url": "data:image/png;base64,iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"})
    );
    // a result without images keeps the plain string output
    assert_eq!(input[3]["type"], serde_json::json!("function_call_output"));
    assert_eq!(input[3]["call_id"], serde_json::json!("c2"));
    assert_eq!(input[3]["output"], serde_json::json!("plain text result"));
    assert_eq!(input.len(), 4, "{input:?}");
}

#[test]
fn wire_responses_user_image_block_becomes_input_image_part() {
    use crate::kernel::llm::Request;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::responses::build_request;

    let req = Request {
        model: "gpt-5".to_owned(),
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
    let input = body["input"].as_array().expect("input array");
    assert_eq!(input.len(), 1, "{input:?}");
    let parts = input[0]["content"].as_array().expect("content parts");
    assert_eq!(
        parts[0],
        serde_json::json!({"type": "input_image", "image_url": "data:image/png;base64,iVBOR"})
    );
    assert_eq!(
        parts[1],
        serde_json::json!({"type": "input_text", "text": "Describe this image."})
    );
}
