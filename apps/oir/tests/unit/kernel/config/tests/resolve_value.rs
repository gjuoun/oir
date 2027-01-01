use super::super::CliOverrides;
use super::super::load::load_with;
use super::super::resolve_value::{resolve_config_value, resolve_with_timeout};
use super::{TempDir, env_with, user_config, write};
use crate::kernel::catalog::Credential;
use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;
fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
#[test]
fn resolve_literal_env_and_bang_command() {
    let e = env(&[("SLIM_MCP_AUTH", "sekret"), ("HOST", "example.test")]);
    assert_eq!(resolve_config_value("plain", &e).unwrap(), "plain");
    let auth = resolve_config_value("${SLIM_MCP_AUTH}", &e).unwrap();
    assert_eq!(auth, "sekret");
    let bearer = resolve_config_value("Bearer ${SLIM_MCP_AUTH}", &e).unwrap();
    assert_eq!(bearer, "Bearer sekret");
    let url = resolve_config_value("https://${HOST}/v1/${SLIM_MCP_AUTH}", &e).unwrap();
    assert_eq!(url, "https://example.test/v1/sekret");
    let err = resolve_config_value("${MISSING_VAR}", &e).unwrap_err();
    assert!(err.contains("MISSING_VAR"), "{err}");
    assert!(resolve_config_value("${UNCLOSED", &e).is_err());
    assert!(resolve_config_value("${}", &e).is_err());
    let e = env(&[("WHO", "world")]);
    let cmd = "!printf '  hello %s\\n' \"$WHO\"";
    assert_eq!(resolve_config_value(cmd, &e).unwrap(), "hello world");
    let err = resolve_config_value("!exit 3", &e).unwrap_err();
    assert!(err.contains("exit 3") || err.contains("code 3"), "{err}");
    let timeout = resolve_with_timeout("!sleep 5", &e, Duration::from_millis(120)).unwrap_err();
    assert!(timeout.contains("timed out"), "{timeout}");
}
#[test]
fn provider_api_key_resolves_all_three_forms() {
    let tmp = TempDir::new("resolve-provider");
    let home = tmp.0.join("home");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let mut env = env_with(&home, &tmp.0.join("xdg"), &tmp.0.join("data"));
    env.insert("MY_KEY".to_owned(), "test-from-env".to_owned());
    let user = user_config(&home);
    let cli = CliOverrides::default();
    let load = |body: &str| {
        write(&user, body);
        load_with(&cwd, &cli, &env)
    };
    let wrap = |key_json: &str| {
        let tmpl = r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key":KEYJSON}},"models":{"m":{"provider":"p"}}}"#;
        tmpl.replace("KEYJSON", key_json)
    };
    let key = |cfg: &crate::kernel::config::Config| cfg.providers["p"].credential.clone();
    let from_env = Credential::ApiKey("test-from-env".to_owned());
    assert_eq!(key(&load(&wrap(r#""${MY_KEY}""#)).unwrap()), from_env);
    let cmd = Credential::ApiKey("test-cmd".to_owned());
    assert_eq!(key(&load(&wrap(r#""!printf test-cmd""#)).unwrap()), cmd);
    let err = load(&wrap(r#""${NOPE_NOT_SET}""#)).unwrap_err().to_string();
    assert!(err.contains("NOPE_NOT_SET"), "{err}");
    assert!(err.contains("providers.p.api_key"), "{err}");
    let body =
        r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key_env":"MY_KEY"}}}"#;
    assert_eq!(key(&load(body).unwrap()), from_env);
    let body = r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key_env":"NOPE_NOT_SET"}}}"#;
    let err = load(body).unwrap_err().to_string();
    assert!(err.contains("NOPE_NOT_SET"), "{err}");
    assert!(err.contains("${NOPE_NOT_SET}"), "{err}");
}
