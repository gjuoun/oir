//! Equivalence tests for the direct completions writer (C-4): the bytes
//! built today must equal the previous Value-tree pipeline
//! (convert_messages + json! + to_vec) for every shape, and the string
//! escaper must match serde_json exactly.

use serde_json::{Value, json};

use super::super::jsonout::push_str;
use super::super::{build_request, convert_messages};
use crate::kernel::catalog::PromptCacheKeyMode;
use crate::kernel::catalog::{
    Compat, Credential, FastMode, MaxTokensField, ModelCaps, ModelSpec, WireApi,
};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::wire::{WireOptions, fast_tier, first_line, resolve_effort};

fn spec(compat: Compat, fast: FastMode) -> ModelSpec {
    ModelSpec {
        id: "group/flash".to_owned(),
        wire: WireApi::Completions,
        base_url: "http://x/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps {
            reasoning: true,
            efforts: vec![],
            fast,
            fast_tier: "priority".to_owned(),
            compat,
            ..ModelCaps::default()
        },
    }
}

/// The pre-C-4 body pipeline, kept as the oracle.
fn oracle(model: &ModelSpec, req: &Request, opts: &WireOptions) -> Vec<u8> {
    let mut messages = convert_messages(&req.messages);
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty())
        && let Some(arr) = messages.as_array_mut()
    {
        let role = if model.caps.compat.supports_developer_role {
            "developer"
        } else {
            "system"
        };
        arr.insert(0, json!({"role": role, "content": system}));
    }
    let mut body = json!({"model": model.id, "stream": true, "messages": messages});
    if model.caps.compat.supports_usage_in_streaming {
        body["stream_options"] = json!({"include_usage": true});
    }
    body[model.caps.compat.max_tokens_field.as_str()] = json!(req.max_tokens);
    let compat = &model.caps.compat;
    let retention24 = (opts.cache_retention == CacheRetention::Long
        && compat.supports_long_cache_retention)
        .then_some("24h");
    let send_key = opts.cache_retention != CacheRetention::None
        && !opts.cache_key.is_empty()
        && (compat.prompt_cache_key_mode == PromptCacheKeyMode::Enabled
            || (compat.prompt_cache_key_mode == PromptCacheKeyMode::Auto
                && (model.base_url.contains("api.openai.com") || retention24.is_some())));
    if send_key {
        body["prompt_cache_key"] = json!(first_line(&opts.cache_key, 64));
    }
    if let Some(retention) = retention24 {
        body["prompt_cache_retention"] = json!(retention);
    }
    if model.caps.reasoning && model.caps.compat.supports_reasoning_effort {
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
                json!({
                    "type": "function",
                    "function": {"name": t.name, "description": t.description, "parameters": t.input_schema},
                })
            })
            .collect();
        body["tools"] = json!(tools);
    }
    serde_json::to_vec(&body).expect("oracle json")
}

fn check(model: &ModelSpec, req: &Request, opts: &WireOptions) {
    let built = build_request(model, "k", req, opts).expect("builds");
    let expected = oracle(model, req, opts);
    assert_eq!(
        String::from_utf8_lossy(&built.body),
        String::from_utf8_lossy(&expected),
        "direct body differs from the Value pipeline"
    );
}

#[test]
fn direct_body_matches_value_pipeline() {
    let req = Request {
        model: "group/flash".to_owned(),
        system: Some(std::sync::Arc::from("sys \"quoted\" \\ \tline\nend\u{1}é")),
        messages: json!([
            {"role": "user", "content": [
                {"type": "text", "text": "plain 中文 😀 \u{7f} \u{1f600}"},
                {"type": "text", "text": ""},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBOR"}},
            ]},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "hmm \"why\"\n"},
                {"type": "text", "text": "answer"},
                {"type": "tool_use", "id": "c1", "name": "read", "input": {"path": "a b.png", "n": 3}},
                {"type": "tool_use", "id": "c2", "name": "noargs"},
                {"type": "tool_use", "id": "c3", "name": "scalar", "input": 7},
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "line1\nline2 \"x\" \\ y"},
                {"type": "tool_result", "tool_use_id": "c2", "content": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}], "images": [{"media_type": "image/jpeg", "data": "QUJD"}, {"data": "REVG"}], "is_error": true},
                {"type": "tool_result", "tool_use_id": "c3", "content": [{"type": "text", "text": "arr"}]},
            ]},
            {"role": "assistant", "content": [{"type": "thinking", "thinking": "only\tthinking"}]},
            {"role": "user", "content": "bare string"},
            {"role": "user", "content": []},
            {"role": "user", "content": [{"type": "unknown", "text": "kept"}, {"type": "unknown"}]},
        ]),
        tools: std::sync::Arc::new(vec![
            ToolDef::new(
                "read",
                "Read a file",
                json!({"type": "object", "properties": {"p": {"type": "string"}}}),
            ),
            ToolDef::new("bash", "run \"sh\"", json!({"type": "object"})),
        ]),
        max_tokens: 256,
    };
    let opts = WireOptions {
        effort: "low".to_owned(),
        fast: true,
        cache_retention: CacheRetention::Long,
        cache_key: "sess\nsecond".to_owned(),
    };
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
    // Non-string/non-array content: convert_messages returned that one message.
    let fallback = Request {
        model: "group/flash".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: json!([
            {"role": "user", "content": [{"type": "text", "text": "dropped"}]},
            {"role": "assistant", "content": 42},
            {"role": "user", "content": "also dropped"},
        ]),
        tools: std::sync::Arc::default(),
        max_tokens: 16,
    };
    check(
        &spec(Compat::default(), FastMode::None),
        &fallback,
        &WireOptions::default(),
    );
    // Messages not an array: empty array, system still prepended.
    let scalar = Request {
        model: "group/flash".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: json!("oops"),
        tools: std::sync::Arc::default(),
        max_tokens: 16,
    };
    check(
        &spec(Compat::default(), FastMode::None),
        &scalar,
        &WireOptions::default(),
    );
    // No system, no messages, empty system string, no tools.
    for system in [None, Some(std::sync::Arc::from(""))] {
        let empty = Request {
            model: "group/flash".to_owned(),
            system,
            messages: json!([]),
            tools: std::sync::Arc::default(),
            max_tokens: 1,
        };
        check(
            &spec(Compat::default(), FastMode::None),
            &empty,
            &WireOptions::default(),
        );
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
    // Every control byte plus specials at each position of an 8-byte window.
    for b in 0u8..0x20 {
        corpus.push(format!("abc{}defghij", char::from(b)));
        corpus.push(format!("{}0123456789", char::from(b)));
        corpus.push(format!("0123456789{}", char::from(b)));
    }
    for pos in 0..24 {
        let mut s = "abcdefghijklmnopqrstuvwx".to_owned();
        s.insert(pos, '"');
        corpus.push(s.clone());
        let mut t = "abcdefghijklmnopqrstuvwx".to_owned();
        t.insert(pos, '\\');
        corpus.push(t);
        let mut u = "abcdefghijklmnopqrstuvwx".to_owned();
        u.insert(pos, '\u{7f}');
        corpus.push(u);
    }
    for s in &corpus {
        let mut out = Vec::new();
        push_str(&mut out, s);
        assert_eq!(
            String::from_utf8(out).expect("utf8"),
            serde_json::to_string(s).expect("json"),
            "input: {s:?}"
        );
    }
}
