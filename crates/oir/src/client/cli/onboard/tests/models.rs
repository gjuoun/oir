use std::collections::{BTreeMap, VecDeque};

use super::*;

fn seed_two_provider_config(dir: &Path) {
    let cfg_dir = dir.join("cfg");
    std::fs::create_dir_all(&cfg_dir).expect("cfg dir");
    std::fs::write(
        cfg_dir.join("config.json"),
        r#"{"effort":"low","model":"m1","providers":{"p1":{"api":"openai-compatible","base_url":"http://old/v1","api_key":"k1"}},"models":{"m1":{"provider":"p1"}}}"#,
    )
    .expect("seed");
}

fn run_lines(path: &Path, lines: &[&str], fetch: &mut Fetch) -> Result<Answers, String> {
    let mut queue: VecDeque<Option<String>> = lines.iter().map(|s| Some((*s).to_owned())).collect();
    let mut out = String::new();
    let mut read = |_p: &str, _h: bool| Ok(queue.pop_front().unwrap_or(None));
    let mut write = |t: &str| out.push_str(t);
    run_interactive(path, &mut read, &mut write, fetch.as_mut())
}

#[test]
fn second_setup_run_appends_provider_and_keeps_existing() {
    let root = temp_dir("second-run");
    seed_two_provider_config(&root);
    let path = root.join("cfg").join("config.json");
    let mut fetch = ok_fetch(&["claude-x"]);
    let answers = run_lines(&path, &["2", "", "", "k2", "1"], &mut fetch).expect("second run");
    assert_eq!(answers.provider, "anthropic");
    let env = BTreeMap::from([(
        "OIR_CONFIG_DIR".to_owned(),
        root.join("cfg").display().to_string(),
    )]);
    let cfg = load_with(&root, &CliOverrides::default(), &env).expect("reload");
    assert_eq!(cfg.providers.len(), 2);
    assert!(cfg.providers.contains_key("p1"));
    assert!(cfg.providers.contains_key("anthropic"));
    assert_eq!(cfg.models.len(), 2);
    assert!(cfg.models.contains_key("m1"));
    assert!(cfg.models.contains_key("claude-x"));
    assert_eq!(cfg.model.as_deref(), Some("m1"));
    assert_eq!(cfg.effort, "low");
}

#[test]
fn duplicate_provider_overwrite_replaces_only_that_provider() {
    let root = temp_dir("overwrite");
    seed_two_provider_config(&root);
    let path = root.join("cfg").join("config.json");
    let mut fetch = ok_fetch(&["m9"]);
    // kind 1 defaults provider name "openai" (new); make it collide with p1 by
    // first adding openai, then overwriting it in a second run.
    run_lines(&path, &["1", "", "", "k-openai", "1"], &mut fetch).expect("add openai");
    let mut fetch = ok_fetch(&["m10"]);
    let answers = run_lines(&path, &["1", "", "overwrite", "", "k-new", "1"], &mut fetch)
        .expect("overwrite openai");
    assert_eq!(answers.provider, "openai");
    let env = BTreeMap::from([(
        "OIR_CONFIG_DIR".to_owned(),
        root.join("cfg").display().to_string(),
    )]);
    let cfg = load_with(&root, &CliOverrides::default(), &env).expect("reload");
    assert_eq!(cfg.providers.len(), 2);
    assert_eq!(
        cfg.providers["openai"].credential,
        Credential::ApiKey("k-new".to_owned())
    );
    assert_eq!(cfg.providers["p1"].base_url, "http://old/v1");
    assert_eq!(cfg.model.as_deref(), Some("m1"));
    assert_eq!(cfg.models.len(), 3);
}

#[test]
fn fetch_failure_writes_manual_model_ids() {
    let root = temp_dir("manual");
    seed_two_provider_config(&root);
    let path = root.join("cfg").join("config.json");
    let mut fetch = err_fetch("GET http://127.0.0.1:9/v1/models failed: refused");
    run_lines(&path, &["1", "", "p2", "", "k", "x1,x2"], &mut fetch).expect("manual fallback");
    let body = std::fs::read_to_string(&path).expect("read config");
    assert!(body.contains("\"x1\""), "{body}");
    assert!(body.contains("\"x2\""), "{body}");
    let env = BTreeMap::from([(
        "OIR_CONFIG_DIR".to_owned(),
        root.join("cfg").display().to_string(),
    )]);
    let cfg = load_with(&root, &CliOverrides::default(), &env).expect("reload");
    assert!(cfg.models.contains_key("x1"));
    assert!(cfg.models.contains_key("x2"));
    assert_eq!(cfg.model.as_deref(), Some("m1"));
}
#[test]
fn interactive_eof_writes_no_file() {
    let root = temp_dir("eof");
    let path = root.join("config.json");
    let mut fetch = ok_fetch(&["m1"]);
    let mut read = |_p: &str, _h: bool| Ok(None);
    let mut write = |_t: &str| {};
    let err = run_interactive(&path, &mut read, &mut write, &mut fetch).expect_err("EOF cancels");
    assert!(err.contains("cancelled"), "{err}");
    assert!(!path.exists(), "no config written on cancel");
}

#[test]
fn needs_onboarding_only_when_both_empty() {
    assert!(needs_onboarding(&cfg_from_body("empty", None)));
    let provider_only = cfg_from_body(
        "prov",
        Some(r#"{"providers":{"p":{"api":"anthropic","base_url":"https://x","api_key":"k"}}}"#),
    );
    assert!(!needs_onboarding(&provider_only));
    let model_only = cfg_from_body(
        "model",
        Some(
            r#"{"providers":{"p":{"api":"anthropic","base_url":"https://x","api_key":"k"}},"models":{"m":{"provider":"p"}}}"#,
        ),
    );
    assert!(!needs_onboarding(&model_only));
}

#[test]
fn guidance_names_path_example_and_init() {
    let text = guidance(Path::new("/tmp/example-oir/config.json"));
    assert!(text.contains("/tmp/example-oir/config.json"), "{text}");
    assert!(text.contains("api_key_env"), "{text}");
    assert!(text.contains("OIR_CONFIG_DIR"), "{text}");
    assert!(text.contains("oir init"), "{text}");
    assert!(text.contains("oir setup"), "{text}");
    assert!(
        text.contains("https://oir.qqntt.com/docs/configuration/"),
        "{text}"
    );
    assert!(text.contains(SCHEMA_URL), "{text}");
}

#[test]
fn template_writes_placeholder_and_preserves_keys() {
    let root = temp_dir("template");
    let path = root.join("config.json");
    std::fs::write(&path, r#"{"effort":"low"}"#).expect("seed existing config");
    write_template(&path).expect("write template");
    let body = std::fs::read_to_string(&path).expect("read template");
    assert!(body.contains("YOUR_API_KEY"), "placeholder: {body}");
    assert!(body.contains("\"effort\": \"low\""), "preserved: {body}");
    let env = BTreeMap::from([("OIR_CONFIG_DIR".to_owned(), root.display().to_string())]);
    let cfg = load_with(&root, &CliOverrides::default(), &env).expect("reload template");
    assert_eq!(
        cfg.providers["openai"].credential,
        Credential::ApiKey("YOUR_API_KEY".to_owned())
    );
    assert_eq!(cfg.model.as_deref(), Some("gpt-5"));
    assert_eq!(cfg.effort, "low");
}
