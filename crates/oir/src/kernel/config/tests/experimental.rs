use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};

fn layers(tag: &str) -> (TempDir, PathBuf, PathBuf, BTreeMap<String, String>) {
    let tmp = TempDir::new(tag);
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let user = xdg_config.join("oir").join("config.json");
    (tmp, cwd, user, env)
}

#[test]
fn config_experimental_layerfs_defaults_off() {
    let (_tmp, cwd, _user, env) = layers("exp-layerfs-default");
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert!(!cfg.experimental_layerfs);
}

#[test]
fn config_experimental_layerfs_bool_and_on_off_strings() {
    let (_tmp, cwd, user, env) = layers("exp-layerfs-values");
    let cli = CliOverrides::default();
    for (body, want) in [
        (r#"{"experimental_layerfs": true}"#, true),
        (r#"{"experimental_layerfs": "on"}"#, true),
        (r#"{"experimental_layerfs": "true"}"#, true),
        (r#"{"experimental_layerfs": false}"#, false),
        (r#"{"experimental_layerfs": "off"}"#, false),
        (r#"{"experimental_layerfs": "false"}"#, false),
    ] {
        write(&user, body);
        assert_eq!(
            load_with(&cwd, &cli, &env).unwrap().experimental_layerfs,
            want,
            "{body}"
        );
    }
    // The project layer may set it too; the later layer wins.
    write(&user, r#"{"experimental_layerfs": true}"#);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"experimental_layerfs": false}"#,
    );
    assert!(!load_with(&cwd, &cli, &env).unwrap().experimental_layerfs);
}

#[test]
fn config_experimental_layerfs_invalid() {
    let (_tmp, cwd, user, env) = layers("exp-layerfs-invalid");
    let cli = CliOverrides::default();
    for body in [
        r#"{"experimental_layerfs": "bogus"}"#,
        r#"{"experimental_layerfs": 42}"#,
    ] {
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err();
        assert!(err.to_string().contains("experimental_layerfs"), "{err}");
    }
}
