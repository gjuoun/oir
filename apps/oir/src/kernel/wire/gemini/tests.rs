use super::build_request;

mod images;
mod suite {
    use serde_json::json;

    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::{Request, StreamDelta, ToolDef};
    use crate::kernel::transport::SseParser;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::gemini::GeminiParser;

    fn spec() -> ModelSpec {
        ModelSpec {
            id: "gemini-2.5-pro".to_owned(),
            wire: WireApi::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            credential: Credential::ApiKey("gemini".to_owned()),
            caps: ModelCaps::default(),
        }
    }

    #[test]
    fn config_bind_wire_gemini_fields() {
        use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec, WireApi};
        use crate::kernel::llm::Request;
        use crate::kernel::wire::WireOptions;

        let req = Request {
            model: "gemini-3.1-pro".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::default(),
            max_tokens: 128,
        };
        let body_of = |spec: &crate::kernel::catalog::ModelSpec, opts: &WireOptions| {
            let built = super::build_request(spec, "k", &req, opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };

        // Gemini 3: clamped uppercase thinkingLevel.
        let gemini3 = ModelSpec {
            id: "gemini-3.1-pro".to_owned(),
            wire: WireApi::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec!["low".to_owned(), "medium".to_owned(), "high".to_owned()],
                fast: FastMode::None,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let medium = WireOptions {
            effort: "medium".to_owned(),
            ..WireOptions::default()
        };
        let body = body_of(&gemini3, &medium);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"],
            json!({"includeThoughts": true, "thinkingLevel": "MEDIUM"})
        );
        let max = WireOptions {
            effort: "max".to_owned(),
            ..WireOptions::default()
        };
        let body = body_of(&gemini3, &max);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            json!("HIGH"),
            "max clamps to the highest accepted level"
        );

        // Gemini 2.5: dynamic thinkingBudget, no level, no fast tier.
        let gemini25 = ModelSpec {
            id: "gemini-2.5-pro".to_owned(),
            wire: WireApi::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::None,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let fast = WireOptions {
            effort: "low".to_owned(),
            fast: true,
            ..WireOptions::default()
        };
        let body = body_of(&gemini25, &fast);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"],
            json!({"includeThoughts": true, "thinkingBudget": -1})
        );
        assert!(body.get("service_tier").is_none());

        // Conservative caps: no thinkingConfig.
        let mut muted = gemini3;
        muted.caps = ModelCaps::default();
        let body = body_of(&muted, &medium);
        assert!(body["generationConfig"].get("thinkingConfig").is_none());
    }

    #[test]
    fn config_bind_thinking_level_map_gemini_uppercase() {
        use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, ThinkingLevelMap, WireApi};
        use crate::kernel::llm::Request;
        use crate::kernel::wire::WireOptions;
        use std::collections::BTreeMap;

        let req = Request {
            model: "gemini-3.1-pro".to_owned(),
            system: None,
            messages: json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::default(),
            max_tokens: 128,
        };
        let levels: BTreeMap<String, Option<String>> =
            [("medium".to_owned(), Some("high".to_owned()))]
                .into_iter()
                .collect();
        let spec = ModelSpec {
            id: "gemini-3.1-pro".to_owned(),
            wire: WireApi::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                thinking_level_map: ThinkingLevelMap { levels },
                ..ModelCaps::default()
            },
        };
        let opts = WireOptions {
            effort: "medium".to_owned(),
            ..WireOptions::default()
        };
        let built = super::build_request(&spec, "k", &req, &opts).expect("builds");
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("JSON body");
        assert_eq!(
            body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            json!("HIGH"),
            "mapped value is uppercased on the Gemini wire"
        );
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
        let req = Request {
            model: "gemini-2.5-pro".to_owned(),
            system: Some(std::sync::Arc::from("Be concise.")),
            messages: json!([
                {"role": "user", "content": [{"type": "text", "text": "Weather in Paris?"}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "hidden"},
                    {"type": "tool_use", "id": "c1", "name": "get_weather", "input": {"city": "Paris"}}
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "c1", "content": "sunny"},
                    {"type": "tool_result", "tool_use_id": "unknown", "content": "oops", "is_error": true}
                ]},
            ]),
            tools: std::sync::Arc::new(vec![ToolDef::new("get_weather", "Get weather.", schema)]),
            max_tokens: 512,
        };
        let built = super::build_request(&spec(), "test-key", &req, &WireOptions::default())
            .expect("builds");
        assert_eq!(
            built.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse"
        );
        assert!(
            built
                .headers
                .contains(&("x-goog-api-key".to_owned(), "test-key".to_owned())),
            "{:?}",
            built.headers
        );
        assert!(
            built
                .headers
                .contains(&("content-type".to_owned(), "application/json".to_owned()))
        );
        assert!(
            built
                .headers
                .contains(&("accept".to_owned(), "text/event-stream".to_owned()))
        );
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("JSON");
        assert_eq!(
            body["systemInstruction"],
            json!({"parts": [{"text": "Be concise."}]})
        );
        assert_eq!(body["generationConfig"]["maxOutputTokens"], json!(512));
        let contents = body["contents"].as_array().expect("contents");
        assert_eq!(contents[0]["role"], json!("user"));
        assert_eq!(
            contents[0]["parts"][0],
            json!({"text": "Weather in Paris?"})
        );
        assert_eq!(contents[1]["role"], json!("model"));
        assert_eq!(
            contents[1]["parts"][0]["functionCall"]["name"],
            json!("get_weather")
        );
        assert_eq!(
            contents[1]["parts"][0]["functionCall"]["args"],
            json!({"city": "Paris"})
        );
        assert_eq!(
            contents[1]["parts"].as_array().expect("parts").len(),
            1,
            "thinking skipped: {contents:?}"
        );
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["name"],
            json!("get_weather"),
            "tool-result name recovered by id"
        );
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["response"],
            json!({"output": "sunny"})
        );
        assert_eq!(
            contents[2]["parts"][1]["functionResponse"]["response"],
            json!({"error": "oops"})
        );
        let decl = &body["tools"][0]["functionDeclarations"][0];
        assert_eq!(decl["name"], json!("get_weather"));
        let cleaned = &decl["parametersJsonSchema"];
        assert!(
            cleaned.get("$schema").is_none() && cleaned.get("$id").is_none(),
            "meta keys dropped: {cleaned}"
        );
        assert_eq!(cleaned["required"], json!(["city"]));
        assert_eq!(cleaned["properties"]["nested"]["required"], json!(["a"]));
        assert!(cleaned["properties"]["city"].get("$comment").is_none());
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
        let thinking: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Thinking(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let text: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(thinking, "Thinking here.");
        assert_eq!(text, "I'll check.");
        assert_eq!(result.thinking, "Thinking here.");
        assert_eq!(result.text, "I'll check.");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        assert_eq!(result.tool_calls[0].id, "call_get_weather_1");
        assert_eq!(result.tool_calls[0].name, "get_weather");
        assert_eq!(result.tool_calls[0].arguments, "{\"city\":\"Paris\"}");
        assert_eq!(result.tool_calls[0].args(), Some(json!({"city": "Paris"})));
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 11);
        assert_eq!(result.usage.output_tokens, 10);
        assert_eq!(result.message_id.as_deref(), Some("g1"));
        assert_eq!(result.model.as_deref(), Some("gemini-2.5-pro"));
        assert!(!result.cutoff);
    }
}
