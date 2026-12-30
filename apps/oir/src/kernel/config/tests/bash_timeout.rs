use std::fs;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};

#[test]
fn config_bash_timeout_key_removed() {
    let tmp = TempDir::new("bash-timeout");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let cli = CliOverrides::default();

    // Without the key the config loads; the timeout is no longer a config field.
    load_with(&cwd, &cli, &env).unwrap();

    // The user config is rejected and the error names the key, OIR-119 and 30 s.
    let user = home
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    write(&user, r#"{"bash_timeout_ms": 200}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("bash_timeout_ms"), "unexpected error: {err}");
    assert!(err.contains("OIR-119"), "unexpected error: {err}");
    assert!(err.contains("30 s"), "unexpected error: {err}");

    // Any value is rejected, 0 included, and the project config is checked too.
    let _ = fs::remove_file(&user);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"bash_timeout_ms": 0}"#,
    );
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("bash_timeout_ms"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
}
