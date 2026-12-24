use std::fs;

use super::super::load::load_with;
use super::super::{CliOverrides, SkillsConfig};
use super::{TempDir, env_with, write};

#[test]
fn config_skills_keys_and_precedence() {
    let tmp = TempDir::new("skills-keys");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();

    // Defaults.
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert!(cfg.skills.shared_roots);
    assert_eq!(cfg.skills.exclude, [] as [std::string::String; 0]);
    assert_eq!(cfg.skills.roots, []);
    assert_eq!(cfg.skills, SkillsConfig::default());

    // Trusted user config: disable shared, exclude, roots kept verbatim.
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{"skills":{"shared_roots":false,"exclude":["noisy"],"roots":["~/team-skills","/opt/skills"]}}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert!(!cfg.skills.shared_roots);
    assert!(cfg.skills.is_excluded("noisy"));
    assert_eq!(cfg.skills.roots.len(), 2);
    assert_eq!(cfg.skills.roots[0].path, "~/team-skills");
    assert!(cfg.skills.roots[0].trusted);
    assert_eq!(cfg.skills.roots[1].path, "/opt/skills");
    assert!(cfg.skills.roots[1].trusted);

    // Untrusted project: cannot re-enable shared_roots, exclude
    // accumulates/dedupes, roots confined to cwd relative paths.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"skills":{"shared_roots":true,"exclude":["repo-skip","noisy"],"roots":["/etc/skills","~/evil","../outside","sub/../local-skills","local-extra"]}}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert!(!cfg.skills.shared_roots, "project cannot re-enable");
    assert_eq!(
        cfg.skills.exclude,
        vec!["noisy".to_string(), "repo-skip".to_string()]
    );
    assert_eq!(cfg.skills.roots.len(), 4);
    assert_eq!(cfg.skills.roots[2].path, "sub/../local-skills");
    assert!(!cfg.skills.roots[2].trusted);
    assert_eq!(cfg.skills.roots[3].path, "local-extra");
    assert!(!cfg.skills.roots[3].trusted);

    // Untrusted project may still disable shared_roots.
    let tmp2 = TempDir::new("skills-keys2");
    let cwd2 = tmp2.0.join("project");
    fs::create_dir_all(&cwd2).unwrap();
    write(
        &cwd2.join(".oir").join("config.json"),
        r#"{"skills":{"shared_roots":false}}"#,
    );
    let cfg = load_with(&cwd2, &none_cli, &env).unwrap();
    // env's xdg user config also disables it; now remove that file effect
    // by using a fresh env without user config.
    assert!(!cfg.skills.shared_roots);
    let env2 = env_with(
        &tmp2.0.join("home"),
        &tmp2.0.join("xdg"),
        &tmp2.0.join("data"),
    );
    let cfg = load_with(&cwd2, &none_cli, &env2).unwrap();
    assert!(!cfg.skills.shared_roots, "project opt-out applies");

    // Type errors name the skills.* key.
    for (body, key) in [
        (r#"{"skills":false}"#, "skills"),
        (r#"{"skills":{"shared_roots":"no"}}"#, "skills.shared_roots"),
        (r#"{"skills":{"exclude":"a"}}"#, "skills.exclude"),
        (r#"{"skills":{"exclude":[""]}}"#, "skills.exclude"),
        (r#"{"skills":{"exclude":[123]}}"#, "skills.exclude"),
        (r#"{"skills":{"roots":"x"}}"#, "skills.roots"),
        (r#"{"skills":{"roots":[""]}}"#, "skills.roots"),
        (r#"{"skills":{"roots":[123]}}"#, "skills.roots"),
    ] {
        write(&cwd2.join(".oir").join("config.json"), body);
        let err = load_with(&cwd2, &none_cli, &env2).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} must name {key}: {err}");
    }
}
