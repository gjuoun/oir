//! Config value resolution tests (OIR-191): literal, `${VAR}` +
//! embedded interpolation, `!command` (trim, timeout, non-zero),
//! and provider apiKey through the same rules.

use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::super::resolve_value::{resolve_config_value, resolve_with_timeout};
use super::{TempDir, env_with, write};

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn resolve_literal_and_env_interpolation() {
    let e = env(&[("SLIM_MCP_AUTH", "sekret"), ("HOST", "example.test")]);
    assert_eq!(resolve_config_value("plain", &e).unwrap(), "plain");
    assert_eq!(
        resolve_config_value("${SLIM_MCP_AUTH}", &e).unwrap(),
        "sekret"
    );
    assert_eq!(
        resolve_config_value("Bearer ${SLIM_MCP_AUTH}", &e).unwrap(),
        "Bearer sekret"
    );
    assert_eq!(
        resolve_config_value("https://${HOST}/v1/${SLIM_MCP_AUTH}", &e).unwrap(),
        "https://example.test/v1/sekret"
    );
    let err = resolve_config_value("${MISSING_VAR}", &e).unwrap_err();
    assert!(err.contains("MISSING_VAR"), "{err}");
    assert!(resolve_config_value("${UNCLOSED", &e).is_err());
    assert!(resolve_config_value("${}", &e).is_err());
}

#[test]
fn resolve_bang_command_trims_and_errors() {
    let e = env(&[("WHO", "world")]);
    assert_eq!(
        resolve_config_value("!printf '  hello %s\\n' \"$WHO\"", &e).unwrap(),
        "hello world"
    );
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
    env.insert("MY_KEY".to_owned(), "sk-from-env".to_owned());
    let user = home.join(".oir").join("profile").join("default");
    let load = |body: &str| {
        write(&user.join("config.json"), body);
        load_with(&cwd, &CliOverrides::default(), &env)
    };
    let wrap = |key_json: &str| {
        let tmpl = r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key":KEYJSON}},"models":{"m":{"provider":"p"}}}"#;
        tmpl.replace("KEYJSON", key_json)
    };
    let cfg = load(&wrap(r#""${MY_KEY}""#)).unwrap();
    assert_eq!(
        cfg.providers["p"].credential,
        crate::kernel::catalog::Credential::ApiKey("sk-from-env".to_owned())
    );
    let cfg = load(&wrap(r#""!printf sk-cmd""#)).unwrap();
    assert_eq!(
        cfg.providers["p"].credential,
        crate::kernel::catalog::Credential::ApiKey("sk-cmd".to_owned())
    );
    let err = load(&wrap(r#""${NOPE_NOT_SET}""#)).unwrap_err().to_string();
    assert!(err.contains("NOPE_NOT_SET"), "{err}");
    assert!(err.contains("providers.p.api_key"), "{err}");
    // Legacy api_key_env is equivalent to api_key: "${VAR}" (OIR-191).
    let cfg = load(
        r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key_env":"MY_KEY"}}}"#,
    )
    .unwrap();
    assert_eq!(
        cfg.providers["p"].credential,
        crate::kernel::catalog::Credential::ApiKey("sk-from-env".to_owned())
    );
    let err = load(
        r#"{"providers":{"p":{"api":"anthropic","base_url":"http://x","api_key_env":"NOPE_NOT_SET"}}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("NOPE_NOT_SET"), "{err}");
    assert!(err.contains("${NOPE_NOT_SET}"), "{err}");
}
