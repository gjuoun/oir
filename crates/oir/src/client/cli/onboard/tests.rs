use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::defaults::{ApiKind, SCHEMA_URL};
use super::*;
use crate::kernel::config::{CliOverrides, load_with};

mod models;

pub(super) type Fetch = Box<dyn FnMut(&ApiKind, &str, &Credential) -> Result<Vec<String>, String>>;

pub(super) fn ok_fetch(ids: &[&str]) -> Fetch {
    let ids: Vec<String> = ids.iter().map(|s| (*s).to_owned()).collect();
    Box::new(move |_k, _b, _c| Ok(ids.clone()))
}

pub(super) fn err_fetch(reason: &str) -> Fetch {
    let reason = reason.to_owned();
    Box::new(move |_k, _b, _c| Err(reason.clone()))
}

pub(super) struct Flow {
    pub(super) answers: Result<Answers, String>,
    pub(super) hidden: Vec<bool>,
    pub(super) out: String,
}

pub(super) fn drive(
    lines: &[&str],
    existing: &Map<String, Value>,
    fetch: &mut ModelFetcher,
) -> Flow {
    let mut queue: VecDeque<Option<String>> = lines.iter().map(|s| Some((*s).to_owned())).collect();
    let mut hidden = Vec::new();
    let mut out = String::new();
    let mut prompts = String::new();
    let answers = {
        let mut read = |p: &str, h: bool| {
            prompts.push_str(p);
            hidden.push(h);
            Ok(queue.pop_front().unwrap_or(None))
        };
        let mut write = |t: &str| out.push_str(t);
        prompt_answers(&mut read, &mut write, fetch, existing)
    };
    out.push_str(&prompts);
    Flow {
        answers,
        hidden,
        out,
    }
}

pub(super) fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-onboard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn load_cfg(cwd: &Path, xdg: &Path) -> Config {
    let env = BTreeMap::from([
        ("HOME".to_owned(), cwd.display().to_string()),
        ("XDG_CONFIG_HOME".to_owned(), xdg.display().to_string()),
    ]);
    load_with(cwd, &CliOverrides::default(), &env).expect("load config")
}

fn cfg_from_body(tag: &str, body: Option<&str>) -> Config {
    let root = temp_dir(tag);
    let cwd = root.join("project");
    let xdg = root.join("xdg");
    std::fs::create_dir_all(&cwd).expect("cwd");
    if let Some(body) = body {
        let dir = xdg.join("oir");
        std::fs::create_dir_all(&dir).expect("config dir");
        std::fs::write(dir.join("config.json"), body).expect("write config");
    }
    load_cfg(&cwd, &xdg)
}

#[test]
fn prompt_defaults_on_all_enter() {
    let mut fetch = ok_fetch(&["gpt-5", "gpt-4"]);
    let flow = drive(&["", "", "", "", "", "1"], &Map::new(), &mut fetch);
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.api, "openai-compatible");
    assert_eq!(answers.provider, "openai");
    assert_eq!(answers.base_url, "https://api.openai.com/v1");
    assert_eq!(
        answers.credential,
        Credential::ApiKeyEnv("OPENAI_API_KEY".to_owned())
    );
    assert_eq!(answers.models, vec!["gpt-5".to_owned()]);
    assert_eq!(flow.hidden, vec![false, false, false, true, false, false]);
    assert!(flow.out.contains("1) gpt-5"), "{}", flow.out);
}

#[test]
fn prompt_anthropic_with_typed_key_and_indices() {
    let mut fetch = ok_fetch(&["c1", "c2"]);
    let flow = drive(
        &["2", "", "", "sk-ant-test", "1,2"],
        &Map::new(),
        &mut fetch,
    );
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.api, "anthropic");
    assert_eq!(answers.provider, "anthropic");
    assert_eq!(answers.base_url, "https://api.anthropic.com/v1");
    assert_eq!(
        answers.credential,
        Credential::ApiKey("sk-ant-test".to_owned())
    );
    assert_eq!(answers.models, vec!["c1".to_owned(), "c2".to_owned()]);
    assert_eq!(flow.hidden, vec![false, false, false, true, false]);
}

#[test]
fn prompt_invalid_type_and_invalid_selection_reprompt() {
    let mut fetch = ok_fetch(&["g1", "g2"]);
    let flow = drive(
        &[
            "9",
            "gemini",
            "",
            "https://example.test/v1beta",
            "",
            "MY_GEMINI_KEY",
            "0",
            "2",
        ],
        &Map::new(),
        &mut fetch,
    );
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.api, "gemini");
    assert_eq!(
        answers.credential,
        Credential::ApiKeyEnv("MY_GEMINI_KEY".to_owned())
    );
    assert_eq!(answers.models, vec!["g2".to_owned()]);
    assert!(flow.out.contains("unknown API type"), "{}", flow.out);
    assert!(flow.out.contains("out of range"), "{}", flow.out);
}

#[test]
fn prompt_fetch_failure_falls_back_to_manual_models() {
    let mut fetch = err_fetch("connection refused");
    let flow = drive(&["1", "", "", "sk", "m1, m2"], &Map::new(), &mut fetch);
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.models, vec!["m1".to_owned(), "m2".to_owned()]);
    assert!(
        flow.out
            .contains("could not fetch models: connection refused"),
        "{}",
        flow.out
    );
}

#[test]
fn prompt_duplicate_provider_rename_or_overwrite() {
    let existing = Map::from_iter([("providers".to_owned(), serde_json::json!({ "openai": {} }))]);
    let mut fetch = ok_fetch(&["m1"]);
    let flow = drive(&["1", "", "p2", "", "k", "1"], &existing, &mut fetch);
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.provider, "p2");
    assert!(flow.out.contains("already exists"), "{}", flow.out);

    let mut fetch = ok_fetch(&["m1"]);
    let flow = drive(&["1", "", "overwrite", "", "k", "1"], &existing, &mut fetch);
    let answers = flow.answers.expect("answers");
    assert_eq!(answers.provider, "openai");
}

#[test]
fn prompt_eof_cancels() {
    let mut fetch = ok_fetch(&["m1"]);
    let flow = drive(&["1"], &Map::new(), &mut fetch);
    let err = flow.answers.expect_err("EOF must cancel");
    assert!(err.contains("cancelled"), "{err}");
}

#[test]
fn build_config_shape_and_merge_preserves_keys() {
    let answers = Answers {
        api: "responses".to_owned(),
        provider: "openai".to_owned(),
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("sk-x".to_owned()),
        models: vec!["gpt-5".to_owned(), "gpt-6".to_owned()],
    };
    let mut existing = Map::new();
    existing.insert("effort".to_owned(), Value::String("low".to_owned()));
    existing.insert(
        "mcp".to_owned(),
        serde_json::json!({ "mcpServers": { "keep": {} } }),
    );
    let value = build_config(existing, &answers);
    assert_eq!(value["$schema"], SCHEMA_URL);
    assert_eq!(value["model"], "gpt-5");
    assert_eq!(value["providers"]["openai"]["api"], "responses");
    assert_eq!(value["providers"]["openai"]["api_key"], "sk-x");
    assert_eq!(value["models"]["gpt-5"]["provider"], "openai");
    assert_eq!(
        value["models"]["gpt-6"],
        serde_json::json!({"provider": "openai"})
    );
    assert_eq!(value["effort"], "low");
    assert!(
        value["mcp"]["mcpServers"].get("keep").is_some(),
        "existing mcp preserved: {value}"
    );
}

#[test]
fn build_config_keeps_existing_model_key() {
    let answers = Answers {
        api: "openai-compatible".to_owned(),
        provider: "p2".to_owned(),
        base_url: "http://x".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        models: vec!["m2".to_owned()],
    };
    let existing: Map<String, Value> = serde_json::from_str(
        r#"{"model":"m1","providers":{"p1":{"api":"openai-compatible","base_url":"http://y","api_key":"k1"}},"models":{"m1":{"provider":"p1"}}}"#,
    )
    .expect("map");
    let value = build_config(existing, &answers);
    assert_eq!(value["model"], "m1");
    assert_eq!(value["providers"]["p1"]["api_key"], "k1");
    assert_eq!(value["providers"]["p2"]["api_key"], "k");
    assert_eq!(value["models"]["m1"]["provider"], "p1");
    assert_eq!(value["models"]["m2"]["provider"], "p2");
}

#[test]
fn write_then_reload_and_mode_0600() {
    let root = temp_dir("write");
    let path = root.join("cfg").join("config.json");
    let mut fetch = ok_fetch(&["gpt-5"]);
    let mut queue: VecDeque<Option<String>> = ["1", "", "", "sk-live", "1"]
        .iter()
        .map(|s| Some((*s).to_owned()))
        .collect();
    let mut out = String::new();
    let answers = {
        let mut read = |_p: &str, _h: bool| Ok(queue.pop_front().unwrap_or(None));
        let mut write = |t: &str| out.push_str(t);
        run_interactive(&path, &mut read, &mut write, &mut fetch).expect("onboarding writes config")
    };
    assert_eq!(answers.models, vec!["gpt-5".to_owned()]);
    assert!(out.contains("wrote "), "{out}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let env = BTreeMap::from([(
        "OIR_CONFIG_DIR".to_owned(),
        root.join("cfg").display().to_string(),
    )]);
    let cfg = load_with(&root, &CliOverrides::default(), &env).expect("reload generated config");
    assert_eq!(cfg.providers.len(), 1);
    assert_eq!(cfg.model.as_deref(), Some("gpt-5"));
    assert_eq!(
        cfg.resolve_model("gpt-5").expect("resolve").wire.as_str(),
        "openai-compatible"
    );
}
