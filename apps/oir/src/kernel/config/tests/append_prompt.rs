use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};

struct Layers {
    tmp: TempDir,
    cwd: PathBuf,
    user_config: PathBuf,
    project_config: PathBuf,
    env: BTreeMap<String, String>,
}

fn layers(tag: &str) -> Layers {
    let tmp = TempDir::new(tag);
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    Layers {
        user_config: home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
        project_config: cwd.join(".oir").join("config.json"),
        cwd,
        env: env_with(&home, &xdg_config, &xdg_data),
        tmp,
    }
}

#[test]
fn config_append_system_prompt_defaults_to_none() {
    let l = layers("append-default");
    let cfg = load_with(&l.cwd, &CliOverrides::default(), &l.env).unwrap();
    assert_eq!(cfg.append_system_prompt, None);
}

#[test]
fn config_append_system_prompt_inline_and_file_variants() {
    let l = layers("append-variants");
    let cli = CliOverrides::default();

    // Inline text, verbatim; an empty string is a no-op.
    write(&l.user_config, r#"{"append_system_prompt": "BE-TERSE"}"#);
    let cfg = load_with(&l.cwd, &cli, &l.env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("BE-TERSE"));
    write(&l.user_config, r#"{"append_system_prompt": ""}"#);
    let cfg = load_with(&l.cwd, &cli, &l.env).unwrap();
    assert_eq!(
        cfg.append_system_prompt, None,
        "empty inline = nothing appended"
    );

    // File variant: relative to the config file's own directory (user layer).
    let user_dir = l.user_config.parent().unwrap().to_path_buf();
    write(&user_dir.join("persona.md"), "PERSONA-FROM-USER-FILE\n");
    write(
        &l.user_config,
        r#"{"append_system_prompt_file": "persona.md"}"#,
    );
    let cfg = load_with(&l.cwd, &cli, &l.env).unwrap();
    assert_eq!(
        cfg.append_system_prompt.as_deref(),
        Some("PERSONA-FROM-USER-FILE\n"),
        "file content is read verbatim"
    );

    // Absolute file paths work too.
    let abs = l.tmp.0.join("elsewhere.txt");
    write(&abs, "ABS-PERSONA");
    write(
        &l.user_config,
        &format!(
            r#"{{"append_system_prompt_file": {}}}"#,
            serde_json::json!(abs.display().to_string())
        ),
    );
    let cfg = load_with(&l.cwd, &cli, &l.env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("ABS-PERSONA"));

    // The untrusted project layer cannot set or override it: a project
    // config with either append key is a config error.
    write(
        &l.user_config,
        r#"{"append_system_prompt": "USER-PERSONA"}"#,
    );
    write(
        &l.project_config,
        r#"{"append_system_prompt_file": "project-persona.md"}"#,
    );
    let err = load_with(&l.cwd, &cli, &l.env).unwrap_err().to_string();
    assert!(err.contains("user config layer"), "{err}");
    fs::remove_file(&l.project_config).unwrap();
    let cfg = load_with(&l.cwd, &cli, &l.env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("USER-PERSONA"));
}

#[test]
fn config_append_system_prompt_rejects_both_keys_and_bad_file() {
    let l = layers("append-errors");
    let cli = CliOverrides::default();

    // Both keys in one config object: the error names the key pair and the file.
    write(
        &l.user_config,
        r#"{"append_system_prompt": "a", "append_system_prompt_file": "p.md"}"#,
    );
    let err = load_with(&l.cwd, &cli, &l.env).unwrap_err().to_string();
    assert!(err.contains("append_system_prompt"), "{err}");
    assert!(err.contains("append_system_prompt_file"), "{err}");
    assert!(err.contains("not both"), "{err}");
    assert!(err.contains("config.json"), "{err}");

    // Unreadable file: the error names the key and the missing path.
    write(
        &l.user_config,
        r#"{"append_system_prompt_file": "missing.md"}"#,
    );
    let err = load_with(&l.cwd, &cli, &l.env).unwrap_err().to_string();
    assert!(err.contains("append_system_prompt_file"), "{err}");
    assert!(err.contains("missing.md"), "{err}");

    // Wrong type and empty path are named too.
    for (body, key) in [
        (r#"{"append_system_prompt": 42}"#, "append_system_prompt"),
        (
            r#"{"append_system_prompt_file": ""}"#,
            "append_system_prompt_file",
        ),
    ] {
        write(&l.user_config, body);
        let err = load_with(&l.cwd, &cli, &l.env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} names {key}: {err}");
    }

    // The untrusted project layer cannot inject system prompt text.
    write(&l.user_config, "{}");
    for body in [
        r#"{"append_system_prompt": "INJECTED"}"#,
        r#"{"append_system_prompt_file": "nope.md"}"#,
    ] {
        write(&l.project_config, body);
        let err = load_with(&l.cwd, &cli, &l.env).unwrap_err().to_string();
        assert!(err.contains("append_system_prompt"), "{err}");
        assert!(err.contains("user config layer"), "{err}");
        assert!(err.contains(".oir/config.json"), "{err}");
    }
}
