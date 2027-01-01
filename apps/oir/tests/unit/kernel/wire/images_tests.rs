use super::super::{WireKind, WireOptions, build};
use super::veq;
use crate::kernel::catalog::ModelSpec;
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::mcp::tests::fixtures::{
    anthropic_spec, completions_spec, gemini_spec, request, responses_spec,
};
use serde_json::{Value, json};
const DATA: &str = "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB";
const OUT: &str = "[image/png image pic.png, 24 bytes, 2x1]";
const URL: &str = "data:image/png;base64,iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB";
fn body(kind: WireKind, spec: &ModelSpec, req: &Request, opts: &WireOptions) -> Value {
    let built = build(kind, spec, "test-key", req, opts).expect("builds");
    serde_json::from_slice(&built.body).expect("JSON")
}
fn tool_result_request(model: &str, max_tokens: u32) -> Request {
    request(
        model,
        None,
        json!([
            {"role": "user", "content": [{"type": "text", "text": "看这张图"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "read", "input": {"path": "pic.png"}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": OUT,
                 "images": [{"media_type": "image/png", "data": DATA}]},
                {"type": "tool_result", "tool_use_id": "c2", "content": "plain text result"}
            ]},
        ]),
        max_tokens,
    )
}
fn user_image_request(model: &str, max_tokens: u32) -> Request {
    request(
        model,
        None,
        json!([
            {"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBOR"}},
                {"type": "text", "text": "Describe this image."}
            ]}
        ]),
        max_tokens,
    )
}
fn assert_gemini(c: &str, b: &Value) {
    let contents = b["contents"].as_array().expect("contents");
    assert_eq!(contents.len(), 3, "{c}: {contents:?}");
    let parts = contents[2]["parts"].as_array().expect("parts");
    assert_eq!(parts.len(), 3, "{c}: {parts:?}");
    let r = &parts[0]["functionResponse"];
    veq(&r["name"], &json!("read"), c);
    veq(&r["response"]["output"], &json!(OUT), c);
    let __a0 = &parts[1]["inlineData"];
    veq(__a0, &json!({"mimeType": "image/png", "data": DATA}), c);
    let __a0 = &parts[2]["functionResponse"]["response"]["output"];
    veq(__a0, &json!("plain text result"), c);
}
fn assert_responses(c: &str, b: &Value) {
    let input = b["input"].as_array().expect("input array");
    veq(&input[1]["type"], &json!("function_call"), c);
    veq(&input[2]["type"], &json!("function_call_output"), c);
    veq(&input[2]["call_id"], &json!("c1"), c);
    let parts = input[2]["output"].as_array().expect("output parts");
    veq(&parts[0], &json!({"type": "input_text", "text": OUT}), c);
    let __a0 = &parts[1];
    veq(__a0, &json!({"type": "input_image", "image_url": URL}), c);
    veq(&input[3]["type"], &json!("function_call_output"), c);
    veq(&input[3]["call_id"], &json!("c2"), c);
    veq(&input[3]["output"], &json!("plain text result"), c);
    assert_eq!(input.len(), 4, "{c}: {input:?}");
}
fn assert_completions(c: &str, b: &Value) {
    let msgs = b["messages"].as_array().expect("messages");
    veq(&msgs[2]["role"], &json!("tool"), c);
    veq(&msgs[2]["tool_call_id"], &json!("c1"), c);
    let text = format!("{OUT}\n[1 image attached in the next message]");
    veq(&msgs[2]["content"], &json!(text), c);
    veq(&msgs[3]["content"], &json!("plain text result"), c);
    veq(&msgs[4]["role"], &json!("user"), c);
    let parts = msgs[4]["content"].as_array().expect("media parts");
    let __a0 = &parts[0];
    let __a1 = &json!({"type": "text", "text": "Media returned by tool call c1:"});
    veq(__a0, __a1, c);
    let __a0 = &parts[1];
    let __a1 = &json!({"type": "image_url", "image_url": {"url": URL}});
    veq(__a0, __a1, c);
    assert_eq!(msgs.len(), 5, "{c}: {msgs:?}");
}
fn assert_anthropic(c: &str, b: &Value) {
    let blocks = b["messages"][2]["content"].as_array().expect("blocks");
    veq(&blocks[0]["type"], &json!("tool_result"), c);
    assert!(blocks[0].get("images").is_none(), "{c}: {blocks:?}");
    let parts = blocks[0]["content"].as_array().expect("content parts");
    veq(&parts[0], &json!({"type": "text", "text": OUT}), c);
    let img = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": DATA}});
    veq(&parts[1], &img, c);
    veq(&blocks[1]["type"], &json!("tool_result"), c);
    veq(&blocks[1]["content"], &json!("plain text result"), c);
}
#[test]
fn tool_result_images_render_per_provider() {
    for (kind, spec, model, max) in [
        (
            WireKind::Completions,
            completions_spec(),
            "group/flash",
            256,
        ),
        (WireKind::Responses, responses_spec(), "gpt-5", 512),
        (WireKind::Gemini, gemini_spec(), "gemini-2.5-pro", 512),
        (
            WireKind::Anthropic,
            anthropic_spec(),
            "claude-sonnet-4-5",
            512,
        ),
    ] {
        let opts = if kind == WireKind::Anthropic {
            WireOptions {
                cache_retention: CacheRetention::None,
                ..WireOptions::default()
            }
        } else {
            WireOptions::default()
        };
        let req = tool_result_request(model, max);
        let b = body(kind, &spec, &req, &opts);
        let c = format!("{kind:?}");
        match kind {
            WireKind::Completions => assert_completions(&c, &b),
            WireKind::Responses => assert_responses(&c, &b),
            WireKind::Gemini => assert_gemini(&c, &b),
            WireKind::Anthropic => assert_anthropic(&c, &b),
        }
    }
}
#[test]
fn user_image_block_renders_per_provider() {
    for (kind, spec, model, max) in [
        (
            WireKind::Completions,
            completions_spec(),
            "group/flash",
            256,
        ),
        (WireKind::Responses, responses_spec(), "gpt-5", 512),
        (WireKind::Gemini, gemini_spec(), "gemini-2.5-pro", 512),
    ] {
        let req = user_image_request(model, max);
        let b = body(kind, &spec, &req, &WireOptions::default());
        let c = format!("{kind:?}");
        match kind {
            WireKind::Gemini => {
                let contents = b["contents"].as_array().expect("contents");
                assert_eq!(contents.len(), 1, "{c}: {contents:?}");
                let parts = contents[0]["parts"].as_array().expect("parts");
                let want = json!({"mimeType": "image/png", "data": "iVBOR"});
                veq(&parts[0]["inlineData"], &want, &c);
                veq(&parts[1]["text"], &json!("Describe this image."), &c);
            }
            WireKind::Responses => {
                let input = b["input"].as_array().expect("input array");
                assert_eq!(input.len(), 1, "{c}: {input:?}");
                let parts = input[0]["content"].as_array().expect("content parts");
                let img =
                    json!({"type": "input_image", "image_url": "data:image/png;base64,iVBOR"});
                veq(&parts[0], &img, &c);
                let __a0 = &parts[1];
                let __a1 = &json!({"type": "input_text", "text": "Describe this image."});
                veq(__a0, __a1, &c);
            }
            WireKind::Completions => {
                let msgs = b["messages"].as_array().expect("messages");
                assert_eq!(msgs.len(), 1, "{c}: {msgs:?}");
                let parts = msgs[0]["content"].as_array().expect("content parts");
                let img = json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBOR"}});
                veq(&parts[0], &img, &c);
                let __a0 = &parts[1];
                let __a1 = &json!({"type": "text", "text": "Describe this image."});
                veq(__a0, __a1, &c);
            }
            WireKind::Anthropic => {}
        }
    }
}
