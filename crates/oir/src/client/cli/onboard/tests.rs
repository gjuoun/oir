use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use super::*;
use crate::kernel::config::{CliOverrides, load_with};

fn run_prompt(lines: &[&str]) -> (Result<Answers, String>, Vec<bool>, String) {
    let mut queue: VecDeque<Option<String>> = lines.iter().map(|s| Some((*s).to_owned())).collect();
    let mut hidden = Vec::new();
    let mut out = String::new();
    let result = {
        let mut read = |h: bool| {
            hidden.push(h);
            Ok(queue.pop_front().unwrap_or(None))
        };
        let mut write = |t: &str| out.push_str(t);
        prompt_answers(&mut read, &mut write)
    };
    (result, hidden, out)
}

fn temp_dir(tag: &str) -> PathBuf {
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
    let (result, hidden, _) = run_prompt(&["", "", "", "", ""]);
    let answers = result.expect("answers");
    assert_eq!(answers.api, "openai-compatible");
    assert_eq!(answers.provider, "openai");
    assert_eq!(answers.base_url, "https://api.openai.com/v1");
    assert_eq!(
        answers.credential,
        Credential::ApiKeyEnv("OPENAI_API_KEY".to_owned())
    );
    assert_eq!(answers.model, "gpt-5");
    assert_eq!(hidden, vec![false, false, true, false, false]);
}

#[test]
fn prompt_anthropic_with_typed_key() {
    let (result, hidden, _) = run_prompt(&["2", "", "sk-ant-test", ""]);
    let answers = result.expect("answers");
    assert_eq!(answers.api, "anthropic");
    assert_eq!(answers.provider, "anthropic");
    assert_eq!(answers.base_url, "https://api.anthropic.com/v1");
    assert_eq!(
        answers.credential,
        Credential::ApiKey("sk-ant-test".to_owned())
    );
    assert_eq!(answers.model, "claude-sonnet-4-5");
    assert_eq!(hidden, vec![false, false, true, false]);
}

#[test]
fn prompt_invalid_type_reprompts_and_env_name_overrides() {
    let (result, _, out) = run_prompt(&[
        "9",
        "gemini",
        "https://example.test/v1beta",
        "",
        "MY_GEMINI_KEY",
        "my-model",
    ]);
    let answers = result.expect("answers");
    assert_eq!(answers.api, "gemini");
    assert_eq!(answers.base_url, "https://example.test/v1beta");
    assert_eq!(
        answers.credential,
        Credential::ApiKeyEnv("MY_GEMINI_KEY".to_owned())
    );
    assert_eq!(answers.model, "my-model");
    assert!(out.contains("unknown API type"), "reprompt shown: {out}");
}

#[test]
fn prompt_eof_cancels() {
    let (result, _, _) = run_prompt(&["1"]);
    let err = result.expect_err("EOF must cancel");
    assert!(err.contains("cancelled"), "{err}");
}
#[test]
fn build_config_shape_and_merge_preserves_keys() {
    let answers = Answers {
        api: "responses".to_owned(),
        provider: "openai".to_owned(),
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("sk-x".to_owned()),
        model: "gpt-5".to_owned(),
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
    assert_eq!(value["effort"], "low");
    assert!(
        value["mcp"]["mcpServers"].get("keep").is_some(),
        "existing mcp preserved: {value}"
    );
}

#[test]
fn write_then_reload_and_mode_0600() {
    let root = temp_dir("write");
    let path = root.join("cfg").join("config.json");
    let mut queue: VecDeque<Option<String>> = ["1", "", "sk-live", ""]
        .iter()
        .map(|s| Some((*s).to_owned()))
        .collect();
    let mut out = String::new();
    let answers = {
        let mut read = |_h: bool| Ok(queue.pop_front().unwrap_or(None));
        let mut write = |t: &str| out.push_str(t);
        run_interactive(&path, &mut read, &mut write).expect("onboarding writes config")
    };
    assert_eq!(answers.model, "gpt-5");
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

#[test]
fn interactive_eof_writes_no_file() {
    let root = temp_dir("eof");
    let path = root.join("config.json");
    let mut read = |_h: bool| Ok(None);
    let mut write = |_t: &str| {};
    let err = run_interactive(&path, &mut read, &mut write).expect_err("EOF cancels");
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
fn will_run_turn_matrix() {
    use crate::client::cli::args::{Command, ServeAction, SessionCommand};
    let mut cli = Cli::default();
    assert!(!will_run_turn(&cli));
    cli.prompt = Some("hi".to_owned());
    assert!(will_run_turn(&cli));
    cli.prompt = None;
    cli.command = Some(Command::Session(SessionCommand::New));
    assert!(!will_run_turn(&cli));
    cli.prompt = Some("hi".to_owned());
    assert!(will_run_turn(&cli));
    cli.prompt = None;
    cli.command = Some(Command::Session(SessionCommand::Continue {
        id: Some("s1".to_owned()),
    }));
    assert!(will_run_turn(&cli));
    cli.command = Some(Command::Session(SessionCommand::List));
    cli.prompt = Some("hi".to_owned());
    assert!(!will_run_turn(&cli));
    cli.command = Some(Command::Serve {
        action: ServeAction::Status,
    });
    assert!(!will_run_turn(&cli));
    cli.command = None;
    cli.prompt = None;
    cli.prompt_file = Some(PathBuf::from("-"));
    assert!(will_run_turn(&cli));
    cli.command = Some(Command::Init);
    cli.prompt = Some("hi".to_owned());
    assert!(!will_run_turn(&cli));
    cli.command = Some(Command::Setup);
    assert!(!will_run_turn(&cli));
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
