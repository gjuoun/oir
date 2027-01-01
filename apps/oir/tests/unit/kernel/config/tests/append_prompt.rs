use super::super::CliOverrides;
use super::super::load::load_with;
use super::{project_config, user_config, write};
use std::fs;
#[test]
fn config_append_system_prompt_inline_and_file_variants() {
    let (tmp, home, _x, _d, cwd, env) = super::tree("append-variants").expect("create tree");
    let cli = CliOverrides::default();
    let user = user_config(&home);
    let project = project_config(&cwd);
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.append_system_prompt, None);
    write(&user, r#"{"append_system_prompt": "BE-TERSE"}"#);
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("BE-TERSE"));
    write(&user, r#"{"append_system_prompt": ""}"#);
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    let __m = "empty inline = nothing appended";
    assert_eq!(cfg.append_system_prompt, None, "{__m}");
    let user_dir = user.parent().unwrap().to_path_buf();
    write(&user_dir.join("persona.md"), "PERSONA-FROM-USER-FILE\n");
    write(&user, r#"{"append_system_prompt_file": "persona.md"}"#);
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    let __a = cfg.append_system_prompt.as_deref();
    let __b = Some("PERSONA-FROM-USER-FILE\n");
    assert_eq!(__a, __b, "file content is read verbatim");
    let abs = tmp.0.join("elsewhere.txt");
    write(&abs, "ABS-PERSONA");
    let abs_json = serde_json::json!(abs.display().to_string());
    write(
        &user,
        &format!(r#"{{"append_system_prompt_file": {abs_json}}}"#),
    );
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("ABS-PERSONA"));
    write(&user, r#"{"append_system_prompt": "USER-PERSONA"}"#);
    let __a0 = r#"{"append_system_prompt_file": "project-persona.md"}"#;
    write(&project, __a0);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("user config layer"), "{err}");
    fs::remove_file(&project).unwrap();
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.append_system_prompt.as_deref(), Some("USER-PERSONA"));
}
#[test]
fn config_append_system_prompt_rejects_both_keys_and_bad_file() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("append-errors").expect("create tree");
    let cli = CliOverrides::default();
    let user = user_config(&home);
    let project = project_config(&cwd);
    let __a0 = r#"{"append_system_prompt": "a", "append_system_prompt_file": "p.md"}"#;
    write(&user, __a0);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("append_system_prompt"), "{err}");
    assert!(err.contains("append_system_prompt_file"), "{err}");
    assert!(err.contains("not both"), "{err}");
    assert!(err.contains("config.json"), "{err}");
    write(&user, r#"{"append_system_prompt_file": "missing.md"}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("append_system_prompt_file"), "{err}");
    assert!(err.contains("missing.md"), "{err}");
    for (body, key) in [
        (r#"{"append_system_prompt": 42}"#, "append_system_prompt"),
        (
            r#"{"append_system_prompt_file": ""}"#,
            "append_system_prompt_file",
        ),
    ] {
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} names {key}: {err}");
    }
    write(&user, "{}");
    for body in [
        r#"{"append_system_prompt": "INJECTED"}"#,
        r#"{"append_system_prompt_file": "nope.md"}"#,
    ] {
        write(&project, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains("append_system_prompt"), "{err}");
        assert!(err.contains("user config layer"), "{err}");
        assert!(err.contains(".oir/config.json"), "{err}");
    }
}
