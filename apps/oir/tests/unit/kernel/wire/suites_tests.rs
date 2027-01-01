pub(super) use super::super::{WireKind, WireOptions, build};
pub(super) use super::veq;
pub(super) use crate::kernel::catalog::{
    Compat, FastMode, MaxTokensField, ModelCaps, ModelSpec, PromptCacheKeyMode, ThinkingLevelMap,
    WireApi,
};
pub(super) use crate::kernel::config::CacheRetention;
pub(super) use crate::kernel::llm::{Request, StreamDelta, ToolDef};
pub(super) use crate::kernel::mcp::tests::fixtures::{
    completions_spec, gemini_spec, model_spec_caps, request, responses_spec, wire_options,
};
pub(super) use crate::kernel::transport::{SseEvent, SseParser};
pub(super) use crate::kernel::wire::completions::CompletionsParser;
pub(super) use crate::kernel::wire::gemini::GeminiParser;
pub(super) use crate::kernel::wire::responses::ResponsesParser;
pub(super) use crate::kernel::wire::tests::{delta_text, delta_thinking};
pub(super) use serde_json::{Value, json};
pub(super) const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub(super) const OPENAI_URL: &str = "https://api.openai.com/v1";
pub(super) const GW_URL: &str = "http://gateway:3425/v1";
pub(super) fn body(kind: WireKind, spec: &ModelSpec, req: &Request, opts: &WireOptions) -> Value {
    let built = build(kind, spec, "k", req, opts).expect("builds");
    serde_json::from_slice(&built.body).expect("JSON body")
}
pub(super) fn hi_request(model: &str, max_tokens: u32) -> Request {
    let msg = json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]);
    request(model, Some("sys"), msg, max_tokens)
}
pub(super) fn gem_caps(efforts: &[&str]) -> ModelCaps {
    let efforts = efforts.iter().map(|s| (*s).to_owned()).collect();
    ModelCaps {
        reasoning: true,
        efforts,
        fast: FastMode::None,
        ..ModelCaps::default()
    }
}
pub(super) fn gem_spec(id: &str, caps: ModelCaps) -> ModelSpec {
    model_spec_caps(id, WireApi::Gemini, GEMINI_URL, "k", caps)
}
pub(super) fn acme() -> ModelSpec {
    let caps = ModelCaps {
        reasoning: true,
        fast: FastMode::None,
        ..ModelCaps::default()
    };
    model_spec_caps("group/flash", WireApi::Completions, GW_URL, "k", caps)
}
#[test]
fn config_bind_wire_gemini_fields() {
    let req = hi_request("gemini-3.1-pro", 128);
    let g3 = gem_spec("gemini-3.1-pro", gem_caps(&["low", "medium", "high"]));
    let effort = |e: &str| WireOptions {
        effort: e.to_owned(),
        ..WireOptions::default()
    };
    let b = body(WireKind::Gemini, &g3, &req, &effort("medium"));
    let w = json!({"includeThoughts": true, "thinkingLevel": "MEDIUM"});
    veq(&b["generationConfig"]["thinkingConfig"], &w, "g3 medium");
    let b = body(WireKind::Gemini, &g3, &req, &effort("max"));
    let level = &b["generationConfig"]["thinkingConfig"]["thinkingLevel"];
    veq(level, &json!("HIGH"), "max clamps to the highest level");
    let g25 = gem_spec("gemini-2.5-pro", gem_caps(&[]));
    let fast = WireOptions {
        effort: "low".to_owned(),
        fast: true,
        ..WireOptions::default()
    };
    let b = body(WireKind::Gemini, &g25, &req, &fast);
    let w = json!({"includeThoughts": true, "thinkingBudget": -1});
    veq(&b["generationConfig"]["thinkingConfig"], &w, "g25 budget");
    assert!(b.get("service_tier").is_none(), "no fast tier");
    let mut muted = g3;
    muted.caps = ModelCaps::default();
    let b = body(WireKind::Gemini, &muted, &req, &effort("medium"));
    assert!(b["generationConfig"].get("thinkingConfig").is_none());
}
#[test]
fn config_bind_thinking_level_map_gemini_uppercase() {
    use std::collections::BTreeMap;
    let req = hi_request("gemini-3.1-pro", 128);
    let __c1 = [("medium".to_owned(), Some("high".to_owned()))].into_iter();
    let levels: BTreeMap<String, Option<String>> = __c1.collect();
    let caps = ModelCaps {
        reasoning: true,
        thinking_level_map: ThinkingLevelMap { levels },
        ..ModelCaps::default()
    };
    let spec = gem_spec("gemini-3.1-pro", caps);
    let opts = WireOptions {
        effort: "medium".to_owned(),
        ..WireOptions::default()
    };
    let b = body(WireKind::Gemini, &spec, &req, &opts);
    let level = &b["generationConfig"]["thinkingConfig"]["thinkingLevel"];
    veq(level, &json!("HIGH"), "mapped level uppercased");
}
#[test]
fn wire_gemini_build_request() {
    let schema = json!({
        "$schema": "http://json-schema.org/draft", "$id": "root",
        "type": "object",
        "properties": {
            "city": {"type": "string", "$comment": "c"},
            "nested": {"type": "object", "properties": {"a": {"type": "string"}}, "required": ["a", "missing"]}
        },
        "required": ["city", "ghost"]
    });
    let mut req = hi_request("gemini-2.5-pro", 512);
    req.system = Some(std::sync::Arc::from("Be concise."));
    req.messages = json!([
        {"role": "user", "content": [{"type": "text", "text": "Weather in Paris?"}]},
        {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "hidden"},
            {"type": "tool_use", "id": "c1", "name": "get_weather", "input": {"city": "Paris"}}
        ]},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "c1", "content": "sunny"},
            {"type": "tool_result", "tool_use_id": "unknown", "content": "oops", "is_error": true}
        ]},
    ]);
    req.tools = std::sync::Arc::new(vec![ToolDef::new("get_weather", "Get weather.", schema)]);
    let __a0 = WireKind::Gemini;
    let __a1 = &gemini_spec();
    let out = build(__a0, __a1, "test-key", &req, &WireOptions::default()).expect("builds");
    let suffix = "/models/gemini-2.5-pro:streamGenerateContent?alt=sse";
    assert_eq!(out.url, format!("{GEMINI_URL}{suffix}"));
    let headers = &out.headers;
    let h = |k: &str, v: &str| headers.contains(&(k.to_owned(), v.to_owned()));
    assert!(h("x-goog-api-key", "test-key"), "{headers:?}");
    assert!(h("content-type", "application/json"));
    assert!(h("accept", "text/event-stream"));
    let b: Value = serde_json::from_slice(&out.body).expect("JSON");
    let w = json!({"parts": [{"text": "Be concise."}]});
    veq(&b["systemInstruction"], &w, "system");
    let __a0 = &b["generationConfig"]["maxOutputTokens"];
    veq(__a0, &json!(512), "max");
    let contents = b["contents"].as_array().expect("contents");
    veq(&contents[0]["role"], &json!("user"), "user role");
    let __a0 = &contents[0]["parts"][0];
    veq(__a0, &json!({"text": "Weather in Paris?"}), "text");
    veq(&contents[1]["role"], &json!("model"), "model role");
    let call = &contents[1]["parts"][0]["functionCall"];
    veq(&call["name"], &json!("get_weather"), "call name");
    veq(&call["args"], &json!({"city": "Paris"}), "call args");
    let parts = contents[1]["parts"].as_array().expect("parts");
    assert_eq!(parts.len(), 1, "thinking skipped: {contents:?}");
    let r = &contents[2]["parts"][0]["functionResponse"];
    veq(&r["name"], &json!("get_weather"), "name recovered by id");
    veq(&r["response"], &json!({"output": "sunny"}), "output");
    let err = &contents[2]["parts"][1]["functionResponse"]["response"];
    veq(err, &json!({"error": "oops"}), "error response");
    let decl = &b["tools"][0]["functionDeclarations"][0];
    veq(&decl["name"], &json!("get_weather"), "decl name");
    let cleaned = &decl["parametersJsonSchema"];
    assert!(cleaned.get("$schema").is_none(), "meta dropped: {cleaned}");
    assert!(cleaned.get("$id").is_none(), "meta dropped: {cleaned}");
    veq(&cleaned["required"], &json!(["city"]), "required cleaned");
    let nested = &cleaned["properties"]["nested"]["required"];
    veq(nested, &json!(["a"]), "nested required");
    let city = &cleaned["properties"]["city"];
    assert!(city.get("$comment").is_none(), "comment dropped");
}
#[test]
fn wire_gemini_sse_parse() {
    const FIXTURE: &str = concat!(
        "data: {\"responseId\":\"g1\",\"modelVersion\":\"gemini-2.5-pro\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Thinking here.\",\"thought\":true}]}}]}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"I'll check.\"},{\"functionCall\":{\"name\":\"get_weather\",\"args\":{\"city\":\"Paris\"}}}]}}]}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":11,\"candidatesTokenCount\":7,\"thoughtsTokenCount\":3}}\n\n",
    );
    let mut parser = SseParser::new();
    let mut gem = GeminiParser::new();
    let mut deltas = Vec::new();
    parser.feed(FIXTURE.as_bytes(), |ev| {
        deltas.extend(gem.handle(&ev).expect("event parses"));
    });
    parser.finish(|ev| deltas.extend(gem.handle(&ev).expect("event parses")));
    let result = gem.finish().expect("finish");
    assert_eq!(delta_thinking(&deltas), "Thinking here.");
    assert_eq!(delta_text(&deltas), "I'll check.");
    assert_eq!(result.thinking, "Thinking here.");
    assert_eq!(result.text, "I'll check.");
    let call = &result.tool_calls[0];
    assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
    assert_eq!(call.id, "call_get_weather_1");
    assert_eq!(call.name, "get_weather");
    assert_eq!(call.arguments, "{\"city\":\"Paris\"}");
    assert_eq!(call.args(), Some(json!({"city": "Paris"})));
    assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(result.usage.input_tokens, 11);
    assert_eq!(result.usage.output_tokens, 10);
    assert_eq!(result.message_id.as_deref(), Some("g1"));
    assert_eq!(result.model.as_deref(), Some("gemini-2.5-pro"));
    assert!(!result.cutoff);
}
