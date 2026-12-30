use std::collections::BTreeMap;
use std::fs;

use super::super::{CliOverrides, load::load_with};
use super::{TempDir, env_with};
use crate::kernel::catalog::{Credential, FastMode, WireApi};

fn load_with_config(body: &str) -> Result<super::super::Config, String> {
    let tmp = TempDir::new("providers");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let mut env = env_with(&home, &xdg_config, &xdg_data);
    env.insert("ANTHROPIC_API_KEY".to_owned(), "sk-ant-test".to_owned());
    env.insert("E".to_owned(), "sk-e".to_owned());
    super::write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
        body,
    );
    load_with(&cwd, &CliOverrides::default(), &env).map_err(|e| e.to_string())
}

const GOOD: &str = r#"{
  "model": "group/flash",
  "providers": {
    "acme": {"api": "openai-compatible", "base_url": "http://gateway:3425/v1", "api_key": "sk-test"},
    "anthropic": {"api": "anthropic", "base_url": "https://api.anthropic.com/v1", "api_key": "${ANTHROPIC_API_KEY}"},
    "openai": {"api": "responses", "base_url": "https://api.openai.com/v1", "api_key": "sk-o"},
    "gemini": {"api": "gemini", "base_url": "https://generativelanguage.googleapis.com/v1beta", "api_key": "sk-g"}
  },
  "models": {
    "group/flash": {"provider": "acme", "reasoning": true},
    "gpt-5": {"provider": "openai", "fast": "service_tier"},
    "gemini-3.1-pro": {"provider": "gemini", "efforts": ["low", "medium", "high"]}
  }
}"#;

#[test]
fn providers_parse_and_resolve_all_four_wires() {
    let cfg = load_with_config(GOOD).unwrap();
    assert_eq!(cfg.providers.len(), 4);
    let flash = cfg.resolve_model("group/flash").unwrap();
    assert_eq!(flash.wire, WireApi::Completions);
    assert_eq!(flash.base_url, "http://gateway:3425/v1");
    assert_eq!(flash.credential, Credential::ApiKey("sk-test".to_owned()));
    assert!(flash.caps.reasoning);
    assert_eq!(flash.caps.fast, FastMode::None);

    let gpt = cfg.resolve_model("gpt-5").unwrap();
    assert_eq!(gpt.wire, WireApi::Responses);
    assert_eq!(gpt.caps.fast, FastMode::ServiceTier);
    assert_eq!(gpt.caps.fast_tier, "priority");

    let gem = cfg.resolve_model("gemini-3.1-pro").unwrap();
    assert_eq!(gem.wire, WireApi::Gemini);
    assert_eq!(gem.caps.efforts, vec!["low", "medium", "high"]);

    // anthropic via a temporary model entry pointing at env credential;
    // resolve the provider credential shape directly.
    let anth = &cfg.providers["anthropic"];
    assert_eq!(anth.api, WireApi::Anthropic);
    assert_eq!(
        anth.credential,
        Credential::ApiKey("sk-ant-test".to_owned())
    );
}

#[test]
fn providers_reject_bad_api_missing_base_and_both_credentials() {
    let cases: &[(&str, &str)] = &[
        (
            r#"{"providers":{"p":{"api":"bogus","base_url":"http://x","api_key":"k"}}}"#,
            "providers.p.api",
        ),
        (
            r#"{"providers":{"p":{"base_url":"http://x","api_key":"k"}}}"#,
            "providers.p.api",
        ),
        (
            r#"{"providers":{"p":{"api":"anthropic","api_key":"k"}}}"#,
            "providers.p.base_url",
        ),
        (
            r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key":"k","api_key_env":"E"}}}"#,
            "providers.p",
        ),
        (
            r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x"}}}"#,
            "providers.p",
        ),
    ];
    for (body, needle) in cases {
        let err = load_with_config(body).unwrap_err();
        assert!(err.contains(needle), "body {body}: {err}");
    }
    // Bad api error lists the four canonical values.
    let err = load_with_config(cases[0].0).unwrap_err();
    for v in ["openai-compatible", "anthropic", "responses", "gemini"] {
        assert!(err.contains(v), "{err}");
    }
    // Both api_key and the legacy api_key_env together still error.
    let err = load_with_config(cases[3].0).unwrap_err();
    assert!(err.contains("only one of"), "{err}");
    // Missing credential error says so.
    let err = load_with_config(cases[4].0).unwrap_err();
    assert!(err.contains("missing credential"), "{err}");
}

#[test]
fn models_require_known_provider_and_resolve_lists_known() {
    let err = load_with_config(
        r#"{"providers":{"acme":{"api":"openai-compatible","base_url":"http://x","api_key":"k"}},"models":{"m1":{"provider":"nope"}}}"#,
    )
    .unwrap_err();
    assert!(err.contains("m1"), "{err}");
    assert!(err.contains("nope"), "{err}");

    let cfg = load_with_config(GOOD).unwrap();
    let err = cfg.resolve_model("unknown-model").unwrap_err().to_string();
    assert!(err.contains("unknown-model"), "{err}");
    assert!(err.contains("group/flash"), "{err}");
    assert!(err.contains("gpt-5"), "{err}");
}

#[test]
fn top_level_base_url_key_is_removed_error() {
    let err = load_with_config(r#"{"base_url":"http://x"}"#).unwrap_err();
    assert!(err.contains("base_url"), "{err}");
    assert!(err.contains("providers"), "{err}");
    assert!(err.contains("removed"), "{err}");
}

#[test]
fn providers_models_merge_key_by_key_across_layers() {
    let tmp = TempDir::new("providers-merge");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let mut env = env_with(&home, &xdg_config, &xdg_data);
    env.insert("E".to_owned(), "sk-e".to_owned());
    super::write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
        r#"{"providers":{"acme":{"api":"openai-compatible","base_url":"http://user/v1","api_key":"k1"}},"models":{"group/flash":{"provider":"acme"}}}"#,
    );
    super::write(
        &cwd.join(".oir").join("config.json"),
        r#"{"providers":{"extra":{"api":"anthropic","base_url":"http://proj/v1","api_key":"${E}"}},"models":{"claude-x":{"provider":"extra"}}}"#,
    );
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert!(
        cfg.providers.contains_key("acme"),
        "{:?}",
        cfg.providers.keys().collect::<Vec<_>>()
    );
    assert!(cfg.providers.contains_key("extra"));
    assert_eq!(
        cfg.resolve_model("group/flash").unwrap().base_url,
        "http://user/v1"
    );
    assert_eq!(
        cfg.resolve_model("claude-x").unwrap().wire,
        WireApi::Anthropic
    );
    let _ = BTreeMap::<String, String>::new();
}
