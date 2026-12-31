//! Real-binary e2e for `oir models`: text listing, `--json` shape, and
//! `--json` staying scoped to `models` (`oir peers --json` errors).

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
    let body = r#"{
      "model": "full",
      "providers": {
        "acme": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}
      },
      "models": {
        "full": {
          "provider": "acme",
          "name": "Full Model",
          "reasoning": true,
          "contextWindow": 200000,
          "maxTokens": 512,
          "input": ["text", "image"],
          "cost": {"input": 2, "output": 6, "cacheRead": 0.25, "cacheWrite": 0.5}
        },
        "aaa-minimal": {"provider": "acme", "reasoning": false}
      }
    }"#;
    fs::write(cfg.join("config.json"), body).unwrap();
    (cfg, work)
}

fn run_bin(cfg: &Path, work: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .env("OIR_CONFIG_DIR", cfg)
        .env("HOME", cfg.parent().unwrap())
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("OIR_PROFILE")
        .current_dir(work)
        .stdin(Stdio::null())
        .output()
        .expect("spawn oir")
}

#[test]
fn models_text_and_json() {
    let (cfg, work) = tree("list");

    let out = run_bin(&cfg, &work, &["models"]);
    assert!(
        out.status.success(),
        "exit {:?} stderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let expected = concat!(
        "aaa-minimal | provider: acme | api: openai-compatible | context: 128000 | maxTokens: 16384\n",
        "full | provider: acme | api: openai-compatible | name: Full Model | context: 200000 | maxTokens: 512 | cost: in 2 out 6 cache_read 0.25 cache_write 0.5 | reasoning | input: text,image\n",
    );
    assert_eq!(stdout, expected);

    let out = run_bin(&cfg, &work, &["models", "--json"]);
    assert!(
        out.status.success(),
        "exit {:?} stderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("models --json is JSON");
    let models = value["models"].as_array().expect("models array");
    assert_eq!(models.len(), 2);
    let minimal = &models[0];
    assert_eq!(minimal["id"], "aaa-minimal");
    assert_eq!(minimal["provider"], "acme");
    assert_eq!(minimal["api"], "openai-compatible");
    assert!(minimal.get("name").is_none(), "minimal: {minimal}");
    assert_eq!(minimal["reasoning"], false);
    assert_eq!(minimal["contextWindow"], 128_000);
    assert_eq!(minimal["maxTokens"], 16_384);
    assert_eq!(minimal["input"], serde_json::json!(["text"]));
    assert_eq!(minimal["cost"]["input"].as_f64(), Some(0.0));
    let full = &models[1];
    assert_eq!(full["id"], "full");
    assert_eq!(full["name"], "Full Model");
    assert_eq!(full["reasoning"], true);
    assert_eq!(full["contextWindow"], 200_000);
    assert_eq!(full["maxTokens"], 512);
    assert_eq!(full["input"], serde_json::json!(["text", "image"]));
    assert_eq!(full["cost"]["input"].as_f64(), Some(2.0));
    assert_eq!(full["cost"]["output"].as_f64(), Some(6.0));
    assert_eq!(full["cost"]["cacheRead"].as_f64(), Some(0.25));
    assert_eq!(full["cost"]["cacheWrite"].as_f64(), Some(0.5));
}

#[test]
fn peers_json_still_unexpected() {
    let (cfg, work) = tree("peers-json");
    let out = run_bin(&cfg, &work, &["peers", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unexpected argument '--json' found"),
        "stderr: {stderr}"
    );
}
