use std::fs;

use super::super::load::load_with;
use super::super::{CliOverrides, Config};
use super::{TempDir, env_with, write};

fn fixture(tag: &str) -> (TempDir, std::path::PathBuf, BTreeEnv) {
    let tmp = TempDir::new(tag);
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    (tmp, cwd, env)
}

type BTreeEnv = std::collections::BTreeMap<String, String>;

fn load(cwd: &std::path::Path, env: &BTreeEnv) -> Config {
    load_with(cwd, &CliOverrides::default(), env).unwrap()
}

#[test]
fn config_media_read_parse_and_merge() {
    let (tmp, cwd, env) = fixture("media-read");
    let user = tmp
        .0
        .join("home")
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    let project = cwd.join(".oir").join("config.json");

    // Default: empty map, media_read falls back to the session model.
    let cfg = load(&cwd, &env);
    assert!(cfg.media_read.is_empty());

    // The user layer parses the per-kind map.
    write(&user, r#"{"media_read": {"image": "vision"}}"#);
    let cfg = load(&cwd, &env);
    assert_eq!(
        cfg.media_read.get("image").map(String::as_str),
        Some("vision")
    );

    // The project layer merges key-by-key.
    write(&project, r#"{"media_read": {"image": "vision-proj"}}"#);
    let cfg = load(&cwd, &env);
    assert_eq!(
        cfg.media_read.get("image").map(String::as_str),
        Some("vision-proj")
    );
    let _ = fs::remove_file(&project);
    let _ = fs::remove_file(&user);
}

#[test]
fn config_media_read_rejects_bad_values() {
    let (tmp, cwd, env) = fixture("media-read-bad");
    let user = tmp
        .0
        .join("home")
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    let none = CliOverrides::default();
    let cases: [(&str, &str); 5] = [
        ("array value", r#"{"media_read": []}"#),
        ("unknown kind", r#"{"media_read": {"pdf": "vision"}}"#),
        ("non-string id", r#"{"media_read": {"image": 7}}"#),
        ("empty id", r#"{"media_read": {"image": ""}}"#),
        ("blank id", r#"{"media_read": {"image": "   "}}"#),
    ];
    for (label, body) in cases {
        write(&user, body);
        let err = load_with(&cwd, &none, &env).unwrap_err().to_string();
        assert!(
            err.contains("media_read"),
            "{label}: error must name the key: {err}"
        );
        assert!(
            err.contains("config.json"),
            "{label}: error must name the file: {err}"
        );
    }
}

#[test]
fn config_media_read_resolve_maps_to_specs() {
    let (tmp, cwd, env) = fixture("media-read-resolve");
    let user = tmp
        .0
        .join("home")
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    write(
        &user,
        r#"{
            "providers": {"acme": {"api": "openai-compatible", "base_url": "https://x.test/v1", "api_key": "k"}},
            "models": {"vision": {"provider": "acme", "input": ["text", "image"]}},
            "media_read": {"image": "vision"}
        }"#,
    );
    let cfg = load(&cwd, &env);
    let specs = cfg.resolve_media_read().unwrap();
    let spec = specs.get("image").expect("image spec");
    assert_eq!(spec.id, "vision");
    assert!(spec.caps.accepts_image());

    // An unknown model id errors and names the config key.
    write(&user, r#"{"media_read": {"image": "nope"}}"#);
    let cfg = load(&cwd, &env);
    let err = cfg.resolve_media_read().unwrap_err();
    assert!(err.contains("media_read.image"), "{err}");
    assert!(err.contains("nope"), "{err}");
}
