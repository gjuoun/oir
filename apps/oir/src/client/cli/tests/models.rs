//! oir models CLI tests: parse + text/json render.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::cfg_for;
use crate::kernel::catalog::{Cost, InputModality, ModelCaps, WireApi};
use crate::kernel::config::{ModelConfig, ProviderConfig};

fn provider(api: WireApi) -> ProviderConfig {
    ProviderConfig {
        api,
        base_url: "http://x/v1".to_owned(),
        credential: crate::kernel::catalog::Credential::ApiKey("k".to_owned()),
    }
}

#[test]
fn models_cli_parse_and_json_flag_only_for_models() {
    use super::super::args::{Cli, Command};
    let cli = Cli::try_parse_from(["oir", "models"]).expect("parse models");
    assert_eq!(cli.command, Some(Command::Models));
    assert!(!cli.json);
    let cli = Cli::try_parse_from(["oir", "models", "--json"]).expect("parse models --json");
    assert_eq!(cli.command, Some(Command::Models));
    assert!(cli.json);
    assert!(
        Cli::try_parse_from(["oir", "models", "extra"]).is_err(),
        "models takes no extra arguments"
    );
    for args in [
        vec!["oir", "peers", "--json"],
        vec!["oir", "-p", "hi", "--json"],
        vec!["oir", "--json"],
        vec!["oir", "models", "--json=1"],
    ] {
        let err = Cli::try_parse_from(args).expect_err("--json only valid for models");
        assert!(
            matches!(err, super::super::args::ParseError::Message(ref m) if m.contains("unexpected argument '--json")),
            "{err}"
        );
    }
    assert!(
        super::super::args::help_text().contains("models"),
        "help lists models"
    );
}

#[test]
fn models_cli_text_sorted_and_sanitized() {
    let mut cfg = cfg_for(
        PathBuf::from("/tmp/models-cli.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    cfg.providers = BTreeMap::from([
        ("acme".to_owned(), provider(WireApi::Completions)),
        ("anth".to_owned(), provider(WireApi::Anthropic)),
    ]);
    let full = ModelCaps {
        name: Some("Flash\nX".to_owned()),
        context_window: 200_000,
        max_tokens: 512,
        input: vec![InputModality::Text, InputModality::Image],
        cost: Cost {
            input: 2.0,
            output: 6.0,
            cache_read: 0.25,
            cache_write: 0.5,
        },
        ..ModelCaps::default()
    };
    cfg.models = BTreeMap::from([
        (
            "zeta".to_owned(),
            ModelConfig {
                provider: "nope".to_owned(),
                caps: ModelCaps::default(),
            },
        ),
        (
            "alpha".to_owned(),
            ModelConfig {
                provider: "acme".to_owned(),
                caps: full,
            },
        ),
        (
            "mid".to_owned(),
            ModelConfig {
                provider: "anth".to_owned(),
                caps: ModelCaps::default(),
            },
        ),
    ]);
    let out = super::super::models::render_models_text(&cfg);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out:?}");
    assert_eq!(
        lines[0],
        "alpha | provider: acme | wireApi: openai-compatible | contextWindow: 200000 | maxTokens: 512 | name: Flash X | input: text,image | cost: input=2 output=6 cacheRead=0.25 cacheWrite=0.5"
    );
    assert_eq!(
        lines[1],
        "mid | provider: anth | wireApi: anthropic | contextWindow: 128000 | maxTokens: 16384 | input: text"
    );
    assert_eq!(
        lines[2],
        "zeta | provider: nope | wireApi: unknown | contextWindow: 128000 | maxTokens: 16384 | input: text"
    );
}

#[test]
fn models_cli_json_and_empty() {
    let mut cfg = cfg_for(
        PathBuf::from("/tmp/models-cli-json.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    assert_eq!(
        super::super::models::render_models_text(&cfg),
        "(no models configured)\n"
    );
    assert_eq!(super::super::models::render_models_json(&cfg).trim(), "[]");
    cfg.providers = BTreeMap::from([("acme".to_owned(), provider(WireApi::Responses))]);
    let caps = ModelCaps {
        name: Some("Named".to_owned()),
        cost: Cost {
            input: 1.5,
            ..Cost::default()
        },
        ..ModelCaps::default()
    };
    cfg.models = BTreeMap::from([
        (
            "b".to_owned(),
            ModelConfig {
                provider: "acme".to_owned(),
                caps,
            },
        ),
        (
            "a".to_owned(),
            ModelConfig {
                provider: "acme".to_owned(),
                caps: ModelCaps::default(),
            },
        ),
    ]);
    let raw = super::super::models::render_models_json(&cfg);
    let value: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
    let arr = value.as_array().expect("array");
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], "a");
    assert_eq!(arr[1]["id"], "b");
    assert_eq!(arr[1]["provider"], "acme");
    assert_eq!(arr[1]["wireApi"], "responses");
    assert_eq!(arr[1]["contextWindow"], 128_000);
    assert_eq!(arr[1]["maxTokens"], 16_384);
    assert_eq!(arr[1]["name"], "Named");
    assert_eq!(arr[1]["input"], serde_json::json!(["text"]));
    assert_eq!(arr[1]["cost"]["input"], 1.5);
    assert_eq!(arr[1]["cost"]["output"], 0.0);
    assert_eq!(arr[1]["cost"]["cacheRead"], 0.0);
    assert_eq!(arr[1]["cost"]["cacheWrite"], 0.0);
    assert!(arr[0].get("name").is_none(), "{raw}");
    assert!(arr[0].get("cost").is_none(), "zero cost omitted: {raw}");
    assert_eq!(arr[0]["input"], serde_json::json!(["text"]));
}
