use std::fs;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};

#[test]
fn config_max_steps_removed() {
    let tmp = TempDir::new("max-steps");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let cli = CliOverrides::default();

    // Without the key the config loads; turns have no step limit field.
    load_with(&cwd, &cli, &env).unwrap();

    // The user config is rejected and the error names the key and OIR-141.
    let user = home
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    write(&user, r#"{"max_steps": 200}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("max_steps"), "unexpected error: {err}");
    assert!(err.contains("OIR-141"), "unexpected error: {err}");
    assert!(err.contains("no step limit"), "unexpected error: {err}");

    // Any value is rejected, 0 included, and the project config is checked too.
    let _ = fs::remove_file(&user);
    write(&cwd.join(".oir").join("config.json"), r#"{"max_steps": 0}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("max_steps"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
}
