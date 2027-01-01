use super::super::CliOverrides;
use super::super::load::load_with;
use super::{project_config, write};
use crate::kernel::peer::parse_peer_template;
const AGY: &str = "---\ntype: acp\ncommand: [\"agy\", \"acp\", \"--dangerously-skip-permissions\"]\nmodel: gemini-helium-low\ndescription: agy via ACP\nenv: {SOME_FLAG: \"1\"}\n---\nyou are a reviewer\n";
const CMD: &str = "command: [\"agy\", \"acp\", \"--dangerously-skip-permissions\"]\n";
#[test]
fn peer_template_parses_valid_agy() {
    let t = parse_peer_template("agy", AGY).unwrap();
    assert_eq!(t.kind.as_str(), "acp");
    let __a = &t.command;
    let __b = &vec!["agy", "acp", "--dangerously-skip-permissions"];
    assert_eq!(__a, __b);
    assert_eq!(t.model.as_deref(), Some("gemini-helium-low"));
    assert_eq!(t.description, "agy via ACP");
    assert_eq!(t.env.get("SOME_FLAG").map(String::as_str), Some("1"));
    assert_eq!(t.prompt, "you are a reviewer");
    let text = "---\ntype: oir\ndescription: a deep reviewer\nmodel: group/flash\neffort: high\n---\nyou review diffs\n";
    let err = parse_peer_template("deep", text).unwrap_err();
    assert!(err.contains("type oir"), "{err}");
    assert!(err.contains("removed"), "{err}");
    assert!(err.contains("agents/*.md"), "{err}");
    assert!(err.contains("deep"), "{err}");
    let __t2 = AGY.replace("model:", "modle:");
    let __t1 = AGY.replace("type: acp", "type: shadow");
    let __t0 = AGY.replace("description: agy via ACP\n", "");
    let cases: &[(&str, String, &str)] = &[
        ("unknown key", __t2, "unknown frontmatter key"),
        ("unknown key name", AGY.replace("model:", "modle:"), "modle"),
        ("non-acp type", __t1, "shadow"),
        ("missing description", __t0, "description"),
        ("missing command", AGY.replace(CMD, ""), "command"),
    ];
    for (case, text, needle) in cases {
        let err = parse_peer_template("agy", text).unwrap_err();
        assert!(err.contains(needle), "{case}: {err}");
    }
    let missing = AGY.replace("type: acp\n", "");
    assert!(parse_peer_template("agy", &missing).is_err());
    let empty_cmd = AGY.replace(
        "[\"agy\", \"acp\", \"--dangerously-skip-permissions\"]",
        "[]",
    );
    assert!(parse_peer_template("agy", &empty_cmd).is_err());
}
const DEEP: &str = "---\ntype: acp\ncommand: [\"agy\", \"acp\"]\ndescription: global deep\nmodel: group/flash\n---\nreview deeply\n";
#[test]
fn peer_template_load_project_overrides_global_and_errors_scoped() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("peers-load").expect("create tree");
    let none_cli = CliOverrides::default();
    let global_peers = super::profile_dir(&home).join("peers");
    write(&global_peers.join("agy.md"), AGY);
    write(&global_peers.join("deep.md"), DEEP);
    let __a0 = &global_peers.join("broken.md");
    write(__a0, &AGY.replace("type: acp", "type: bogus"));
    let project_peers = cwd.join(".oir").join("peers");
    let __a0 = &project_peers.join("deep.md");
    write(__a0, &DEEP.replace("global deep", "project deep"));
    write(&project_peers.join("agy.md"), AGY);
    let __a0 = &project_peers.join("evil.md");
    write(__a0, &AGY.replace("agy via ACP", "project acp"));
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_templates.len(), 0, "{:?}", cfg.peer_errors);
    let mut errors: Vec<&str> = cfg.peer_errors.iter().map(|e| e.name.as_str()).collect();
    errors.sort_unstable();
    assert_eq!(errors, ["agy", "broken", "deep", "evil"]);
    for name in ["deep", "evil"] {
        let e = cfg.peer_errors.iter().find(|e| e.name == name).unwrap();
        let __a = e.message.contains("user config layer");
        assert!(__a, "{name}: {}", e.message);
    }
}
#[test]
fn peer_template_max_parallel_key() {
    let (_tmp, _home, _x, _d, cwd, env) = super::tree("peers-parallel").expect("create tree");
    let none_cli = CliOverrides::default();
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_max_parallel, 10);
    write(&project_config(&cwd), r#"{"peer_max_parallel": 2}"#);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_max_parallel, 2);
    write(&project_config(&cwd), r#"{"peer_max_parallel": 0}"#);
    assert!(load_with(&cwd, &none_cli, &env).is_err());
}
