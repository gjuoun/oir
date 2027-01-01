use super::super::jsonout::push_str;
use super::super::{build_request, convert_messages};
use crate::NamedEnum;
use crate::kernel::catalog::{Compat, FastMode, MaxTokensField, ModelSpec, PromptCacheKeyMode};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::mcp::tests::fixtures::{request, wire_options};
use crate::kernel::wire::{WireOptions, fast_tier, first_line, resolve_effort};
use serde_json::{Value, json};
fn spec(compat: Compat, fast: FastMode) -> ModelSpec {
    let mut spec = crate::kernel::mcp::tests::fixtures::completions_spec();
    spec.caps.reasoning = true;
    spec.caps.fast = fast;
    spec.caps.fast_tier = "priority".to_owned();
    spec.caps.compat = compat;
    spec
}
fn oracle(model: &ModelSpec, req: &Request, opts: &WireOptions) -> Vec<u8> {
    let mut messages = convert_messages(&req.messages);
    let compat = &model.caps.compat;
    if let Some(sys) = req.system.as_deref().filter(|s| !s.is_empty())
        && let Some(arr) = messages.as_array_mut()
    {
        let role = if compat.supports_developer_role {
            "developer"
        } else {
            "system"
        };
        arr.insert(0, json!({"role": role, "content": sys}));
    }
    let mut body = json!({"model": model.id, "stream": true, "messages": messages});
    if compat.supports_usage_in_streaming {
        body["stream_options"] = json!({"include_usage": true});
    }
    let field = compat.max_tokens_field.as_str();
    body[field] = json!(req.max_tokens);
    let long = opts.cache_retention == CacheRetention::Long && compat.supports_long_cache_retention;
    let enabled = compat.prompt_cache_key_mode == PromptCacheKeyMode::Enabled;
    let auto = compat.prompt_cache_key_mode == PromptCacheKeyMode::Auto;
    let on_openai = model.base_url.contains("api.openai.com") || long;
    let send_key = opts.cache_retention != CacheRetention::None
        && !opts.cache_key.is_empty()
        && (enabled || (auto && on_openai));
    if send_key {
        body["prompt_cache_key"] = json!(first_line(&opts.cache_key, 64));
    }
    if long {
        body["prompt_cache_retention"] = json!("24h");
    }
    if model.caps.reasoning && compat.supports_reasoning_effort {
        let effort = resolve_effort(model, &opts.effort);
        if !effort.is_empty() {
            body["reasoning_effort"] = json!(effort);
        }
    }
    if opts.fast && model.caps.fast == FastMode::ServiceTier {
        body["service_tier"] = json!(fast_tier(model));
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                let f = json!({"name": t.name,
        "description": t.description, "parameters": t.input_schema});
                json!({"type": "function",
        "function": f})
            })
            .collect();
        body["tools"] = json!(tools);
    }
    serde_json::to_vec(&body).expect("oracle json")
}
fn check(model: &ModelSpec, req: &Request, opts: &WireOptions) {
    let built = build_request(model, "k", req, opts).expect("builds");
    let expected = oracle(model, req, opts);
    let got = String::from_utf8_lossy(&built.body);
    let want = String::from_utf8_lossy(&expected);
    assert_eq!(got, want, "direct body differs from the Value pipeline");
}
#[test]
fn direct_body_matches_value_pipeline() {
    let mut req = request(
        "group/flash",
        Some("sys \"quoted\" \\ \tline\nend\u{1}é"),
        json!([{"role": "user", "content": [{"type": "text", "text": "plain 中文 😀 \u{7f} \u{1f600}"},
    {"type": "text", "text": ""}, {"type": "image", "source": {"type": "base64", "media_type":
    "image/png", "data": "iVBOR"}},]}, {"role": "assistant", "content": [{"type": "thinking",
    "thinking": "hmm \"why\"\n"}, {"type": "text", "text": "answer"}, {"type": "tool_use", "id":
    "c1", "name": "read", "input": {"path": "a b.png", "n": 3}}, {"type": "tool_use", "id": "c2",
    "name": "noargs"}, {"type": "tool_use", "id": "c3", "name": "scalar", "input": 7},]}, {"role":
    "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content":
    "line1\nline2 \"x\" \\ y"}, {"type": "tool_result", "tool_use_id": "c2", "content": [{"type":
    "text", "text": "a"}, {"type": "text", "text": "b"}], "images": [{"media_type": "image/jpeg",
    "data": "QUJD"}, {"data": "REVG"}], "is_error": true}, {"type": "tool_result", "tool_use_id":
    "c3", "content": [{"type": "text", "text": "arr"}]},]}, {"role": "assistant", "content":
    [{"type": "thinking", "thinking": "only\tthinking"}]}, {"role": "user", "content":
    "bare string"}, {"role": "user", "content": []}, {"role": "user", "content": [{"type":
    "unknown", "text": "kept"}, {"type": "unknown"}]},]),
        256,
    );
    let tool_schema = json!({"type": "object", "properties": {"p": {"type": "string"}}});
    let obj = json!({"type": "object"});
    req.tools = std::sync::Arc::new(vec![
        ToolDef::new("read", "Read a file", tool_schema),
        ToolDef::new("bash", "run \"sh\"", obj),
    ]);
    let opts = wire_options("low", true, CacheRetention::Long, "sess\nsecond");
    check(&spec(Compat::default(), FastMode::ServiceTier), &req, &opts);
    let flipped = Compat {
        max_tokens_field: MaxTokensField::MaxCompletionTokens,
        supports_developer_role: true,
        supports_reasoning_effort: false,
        supports_usage_in_streaming: false,
        supports_strict_mode: false,
        send_session_affinity_headers: false,
        ..Compat::default()
    };
    check(&spec(flipped, FastMode::Speed), &req, &opts);
    let off = WireOptions {
        cache_retention: CacheRetention::None,
        fast: false,
        ..opts.clone()
    };
    check(&spec(Compat::default(), FastMode::ServiceTier), &req, &off);
    let five = WireOptions {
        cache_retention: CacheRetention::Short,
        ..opts.clone()
    };
    check(&spec(Compat::default(), FastMode::None), &req, &five);
}
#[test]
fn direct_body_matches_oracle_on_edges() {
    let base = spec(Compat::default(), FastMode::None);
    let fallback = request(
        "group/flash",
        Some("sys"),
        json!([{"role": "user", "content":
    [{"type": "text", "text": "dropped"}]}, {"role": "assistant", "content": 42}, {"role": "user",
    "content": "also dropped"},]),
        16,
    );
    check(&base, &fallback, &WireOptions::default());
    let scalar = request("group/flash", Some("sys"), json!("oops"), 16);
    check(&base, &scalar, &WireOptions::default());
    for system in [None, Some(std::sync::Arc::from(""))] {
        let empty = Request {
            model: "group/flash".to_owned(),
            system,
            messages: json!([]),
            tools: std::sync::Arc::default(),
            max_tokens: 1,
        };
        check(&base, &empty, &WireOptions::default());
    }
}
#[test]
fn escaper_matches_serde_json() {
    let mut corpus: Vec<String> = vec![
        String::new(),
        "plain ascii text with no escapes at all, long enough for chunks".to_owned(),
        "\"".to_owned(),
        "\\".to_owned(),
        "\u{0}\u{1}\u{1f}\u{8}\t\n\u{c}\r".to_owned(),
        "a\"b\\c\nd\u{2}e".to_owned(),
        "中文 😀 é".to_owned(),
        "01234567\"01234567".to_owned(),
        "0123456789abcdef\\0123456789abcdef".to_owned(),
    ];
    for b in 0u8..0x20 {
        let c = char::from(b);
        corpus.push(format!("abc{c}defghij"));
        corpus.push(format!("{c}0123456789"));
        corpus.push(format!("0123456789{c}"));
    }
    for pos in 0..24 {
        for ch in ['"', '\\', '\u{7f}'] {
            let mut s = "abcdefghijklmnopqrstuvwx".to_owned();
            s.insert(pos, ch);
            corpus.push(s);
        }
    }
    for s in &corpus {
        let mut out = Vec::new();
        push_str(&mut out, s);
        let got = String::from_utf8(out).expect("utf8");
        let want = serde_json::to_string(s).expect("json");
        assert_eq!(got, want, "input: {s:?}");
    }
}
