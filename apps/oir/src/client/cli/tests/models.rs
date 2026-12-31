//! `oir models` CLI tests: parse (incl. `--json` scoping) + text/JSON render.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::cfg_for;
use crate::kernel::catalog::{Cost, Credential, InputModality, ModelCaps, WireApi};
use crate::kernel::config::{ModelConfig, ProviderConfig};

fn models_cfg() -> crate::kernel::config::Config {
    let mut cfg = cfg_for(
        PathBuf::from("/tmp/models-cli.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    cfg.providers.insert(
        "acme".to_owned(),
        ProviderConfig {
            api: WireApi::Completions,
            base_url: "http://127.0.0.1:9/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
        },
    );
    let full = ModelConfig {
        provider: "acme".to_owned(),
        caps: ModelCaps {
            name: Some("Alpha Name".to_owned()),
            reasoning: true,
            context_window: 200_000,
            max_tokens: 512,
            input: vec![InputModality::Text, InputModality::Image],
            cost: Cost {
                input: 1.5,
                output: 6.0,
                cache_read: 0.25,
                cache_write: 0.0,
            },
            ..ModelCaps::default()
        },
    };
    let zeta = ModelConfig {
        provider: "ghost".to_owned(),
        caps: ModelCaps {
            name: Some(String::new()),
            reasoning: false,
            context_window: 128_000,
            max_tokens: 16_384,
            input: vec![InputModality::Text],
            ..ModelCaps::default()
        },
    };
    let mut models: BTreeMap<String, ModelConfig> = BTreeMap::new();
    models.insert("zeta".to_owned(), zeta);
    models.insert("alpha".to_owned(), full);
    models.insert(
        "mid".to_owned(),
        ModelConfig {
            provider: "acme".to_owned(),
            caps: ModelCaps {
                context_window: 32_000,
                max_tokens: 1024,
                ..ModelCaps::default()
            },
        },
    );
    cfg.models = models;
    cfg
}

#[test]
fn models_parse_plain_and_json() {
    let cli = super::super::args::Cli::try_parse_from(["oir", "models"]).expect("parse models");
    assert_eq!(
        cli.command,
        Some(super::super::args::Command::Models { json: false })
    );
    let cli =
        super::super::args::Cli::try_parse_from(["oir", "models", "--json"]).expect("parse json");
    assert_eq!(
        cli.command,
        Some(super::super::args::Command::Models { json: true })
    );
    let cli =
        super::super::args::Cli::try_parse_from(["oir", "--json", "models"]).expect("parse json");
    assert_eq!(
        cli.command,
        Some(super::super::args::Command::Models { json: true })
    );
}

#[test]
fn models_json_without_models_token_errors_before_later_flags() {
    let message =
        |args: &[&str]| match super::super::args::Cli::try_parse_from(args.iter().copied()) {
            Err(super::super::args::ParseError::Message(msg)) => msg,
            other => panic!("expected Message error, got {other:?}"),
        };
    for args in [
        &["oir", "--json", "--help"][..],
        &["oir", "peers", "--json", "-h"][..],
        &["oir", "--json", "--version"][..],
        &["oir", "--json", "--model", "x"][..],
        &["oir", "--json", "-x"][..],
    ] {
        assert_eq!(
            message(args),
            "unexpected argument '--json' found",
            "{args:?}"
        );
    }
}

#[test]
fn models_parse_errors_keep_unexpected_argument() {
    let message =
        |args: &[&str]| match super::super::args::Cli::try_parse_from(args.iter().copied()) {
            Err(super::super::args::ParseError::Message(msg)) => msg,
            other => panic!("expected Message error, got {other:?}"),
        };
    assert_eq!(
        message(&["oir", "models", "extra"]),
        "unexpected argument 'extra' found"
    );
    assert_eq!(
        message(&["oir", "peers", "--json"]),
        "unexpected argument '--json' found"
    );
    assert_eq!(
        message(&["oir", "--json"]),
        "unexpected argument '--json' found"
    );
    assert_eq!(
        message(&["oir", "models", "--json=x"]),
        "unexpected argument '--json' found"
    );
    assert_eq!(
        message(&["oir", "hello", "--json"]),
        "unexpected argument '--json' found"
    );
}

#[test]
fn models_text_render_sorted_with_optional_segments() {
    let cfg = models_cfg();
    let rendered = super::super::models::render_models(&cfg, false);
    let expected = concat!(
        "alpha | provider: acme | api: openai-compatible | name: Alpha Name | context: 200000 | maxTokens: 512 | cost: in 1.5 out 6 cache_read 0.25 | reasoning | input: text,image\n",
        "mid | provider: acme | api: openai-compatible | context: 32000 | maxTokens: 1024\n",
        "zeta | provider: ghost | context: 128000 | maxTokens: 16384\n",
    );
    assert_eq!(rendered, expected);
}

#[test]
fn models_text_sanitizes_control_chars() {
    let mut cfg = models_cfg();
    let model = cfg.models.get_mut("alpha").expect("alpha model");
    model.caps.name = Some("A\nB\u{202e}C".to_owned());
    let rendered = super::super::models::render_models(&cfg, false);
    assert_eq!(rendered.lines().count(), 3, "{rendered:?}");
    assert!(rendered.contains("name: A B C"), "{rendered}");
    assert!(!rendered.contains('\u{202e}'), "{rendered:?}");
}

#[test]
fn models_empty_rendering() {
    let cfg = cfg_for(
        PathBuf::from("/tmp/models-empty.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    assert_eq!(
        super::super::models::render_models(&cfg, false),
        "(no models configured)\n"
    );
    let value: serde_json::Value =
        serde_json::from_str(&super::super::models::render_models(&cfg, true)).expect("json");
    assert_eq!(value, serde_json::json!({ "models": [] }));
}

#[test]
fn models_json_rendering_shape() {
    let cfg = models_cfg();
    let text = super::super::models::render_models(&cfg, true);
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    let models = value["models"].as_array().expect("models array");
    assert_eq!(models.len(), 3);
    let ids: Vec<&str> = models.iter().filter_map(|m| m["id"].as_str()).collect();
    assert_eq!(ids, ["alpha", "mid", "zeta"]);

    let alpha = &models[0];
    assert_eq!(alpha["provider"], "acme");
    assert_eq!(alpha["api"], "openai-compatible");
    assert_eq!(alpha["name"], "Alpha Name");
    assert_eq!(alpha["reasoning"], true);
    assert_eq!(alpha["contextWindow"], 200_000);
    assert_eq!(alpha["maxTokens"], 512);
    assert_eq!(alpha["input"], serde_json::json!(["text", "image"]));
    assert_eq!(alpha["cost"]["input"].as_f64(), Some(1.5));
    assert_eq!(alpha["cost"]["output"].as_f64(), Some(6.0));
    assert_eq!(alpha["cost"]["cacheRead"].as_f64(), Some(0.25));
    assert_eq!(alpha["cost"]["cacheWrite"].as_f64(), Some(0.0));

    let mid = &models[1];
    assert_eq!(mid["api"], "openai-compatible");
    assert!(mid.get("name").is_none(), "mid: {mid}");
    assert_eq!(mid["reasoning"], false);
    assert_eq!(mid["input"], serde_json::json!(["text"]));
    assert_eq!(mid["cost"]["input"].as_f64(), Some(0.0));

    let zeta = &models[2];
    assert_eq!(zeta["provider"], "ghost");
    assert!(zeta.get("api").is_none(), "zeta: {zeta}");
    assert!(zeta.get("name").is_none(), "zeta: {zeta}");
}
