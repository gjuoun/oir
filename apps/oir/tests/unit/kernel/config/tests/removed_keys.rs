use super::super::CliOverrides;
use super::super::load::load_with;
use super::{project_config, user_config, write};
use std::fs;
#[test]
fn config_removed_scalar_keys_rejected() {
    let __t3 = r#"{"bash_timeout_ms": 200}"#;
    let __t4 = &["OIR-119", "30 s"];
    let __t2 = &["OIR-141", "no step limit"];
    let __t0 = &["OIR-79", "contextWindow", "maxTokens"];
    let __t1 = r#"{"compact_threshold": 180000}"#;
    let cases: &[(&str, &str, &str, &[&str])] = &[
        ("bash-timeout", "bash_timeout_ms", __t3, __t4),
        ("max-steps", "max_steps", r#"{"max_steps": 200}"#, __t2),
        ("compact-threshold", "compact_threshold", __t1, __t0),
    ];
    let cli = CliOverrides::default();
    for (tag, key, body, hints) in cases {
        let (_tmp, home, _x, _d, cwd, env) = super::tree(tag).expect("create tree");
        load_with(&cwd, &cli, &env).unwrap();
        let user = user_config(&home);
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "{key}: {err}");
        for hint in *hints {
            assert!(err.contains(hint), "{key} hint {hint}: {err}");
        }
        let _ = fs::remove_file(&user);
        write(&project_config(&cwd), &format!(r#"{{"{key}": 0}}"#));
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "{key} project: {err}");
        assert!(err.contains(".oir/config.json"), "{key} project: {err}");
    }
}
