//! Real-binary e2e for `oir models` (text + --json, empty, --json scope).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn tree(tag: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("oir-models-e2e-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cfg = root.join("cfg");
    let work = root.join("work");
    fs::create_dir_all(&cfg).unwrap();
    fs::create_dir_all(&work).unwrap();
    (cfg, work)
}

fn run_bin(cfg: &Path, work: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .env("OIR_CONFIG_DIR", cfg)
        .env("HOME", cfg.parent().unwrap())
        .current_dir(work)
        .stdin(Stdio::null())
        .output()
        .expect("spawn oir")
}

const CONFIG: &str = r#"{
  "providers": {
    "acme": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"},
    "anth": {"api": "anthropic", "base_url": "http://127.0.0.1:9", "api_key": "k"},
    "gem": {"api": "gemini", "base_url": "http://127.0.0.1:9", "api_key": "k"}
  },
  "models": {
    "zeta": {"provider": "gem"},
    "alpha": {
      "provider": "acme",
      "name": "Flash",
      "contextWindow": 200000,
      "maxTokens": 512,
      "input": ["text", "image"],
      "cost": {"input": 2, "output": 6, "cacheRead": 0.25, "cacheWrite": 0.5}
    },
    "mid": {"provider": "anth"}
  }
}"#;

#[test]
fn models_text_lists_rows_id_ascending() {
    let (cfg, work) = tree("text");
    fs::write(cfg.join("config.json"), CONFIG).unwrap();
    let out = run_bin(&cfg, &work, &["models"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "{stdout:?}");
    assert_eq!(
        lines[0],
        "alpha | provider: acme | wireApi: openai-compatible | contextWindow: 200000 | maxTokens: 512 | name: Flash | input: text,image | cost: input=2 output=6 cacheRead=0.25 cacheWrite=0.5"
    );
    assert_eq!(
        lines[1],
        "mid | provider: anth | wireApi: anthropic | contextWindow: 128000 | maxTokens: 16384 | input: text"
    );
    assert_eq!(
        lines[2],
        "zeta | provider: gem | wireApi: gemini | contextWindow: 128000 | maxTokens: 16384 | input: text"
    );
}

#[test]
fn models_json_is_valid_sorted_array() {
    let (cfg, work) = tree("json");
    fs::write(cfg.join("config.json"), CONFIG).unwrap();
    let out = run_bin(&cfg, &work, &["models", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("valid json array");
    let arr = value.as_array().expect("array");
    assert_eq!(arr.len(), 3, "{stdout}");
    let ids: Vec<&str> = arr.iter().map(|v| v["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["alpha", "mid", "zeta"]);
    let alpha = &arr[0];
    assert_eq!(alpha["provider"], "acme");
    assert_eq!(alpha["wireApi"], "openai-compatible");
    assert_eq!(alpha["contextWindow"], 200_000);
    assert_eq!(alpha["maxTokens"], 512);
    assert_eq!(alpha["name"], "Flash");
    assert_eq!(alpha["input"], serde_json::json!(["text", "image"]));
    assert_eq!(alpha["cost"]["input"], 2.0);
    assert_eq!(alpha["cost"]["output"], 6.0);
    assert_eq!(alpha["cost"]["cacheRead"], 0.25);
    assert_eq!(alpha["cost"]["cacheWrite"], 0.5);
    assert_eq!(arr[2]["wireApi"], "gemini");
    assert!(arr[1].get("name").is_none(), "{stdout}");
    assert!(arr[1].get("cost").is_none(), "zero cost omitted: {stdout}");
    assert_eq!(arr[1]["input"], serde_json::json!(["text"]));
}

#[test]
fn models_empty_prints_no_models_configured() {
    let (cfg, work) = tree("empty");
    fs::write(cfg.join("config.json"), r#"{"providers":{},"models":{}}"#).unwrap();
    let out = run_bin(&cfg, &work, &["models"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "(no models configured)\n"
    );
    let out = run_bin(&cfg, &work, &["models", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let value: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).expect("json");
    assert_eq!(value, serde_json::json!([]));
}

#[test]
fn json_flag_rejected_for_other_commands_and_help_lists_models() {
    let (cfg, work) = tree("scope");
    fs::write(cfg.join("config.json"), CONFIG).unwrap();
    for args in [vec!["peers", "--json"], vec!["-p", "hi", "--json"]] {
        let out = run_bin(&cfg, &work, &args);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("error: unexpected argument '--json'"),
            "{args:?}: {stderr}"
        );
        assert!(
            stderr.contains("Usage: oir [OPTIONS] [PROMPT]"),
            "{args:?}: {stderr}"
        );
    }
    let out = run_bin(&cfg, &work, &["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("models"), "{stdout}");
}
