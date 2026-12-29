//! Peer template parser edge cases: byte-exact offsets (no trailing
//! newline, CRLF), strict frontmatter rules, and layer precedence.

use std::fs;

use super::super::{load_peer_templates, parse_peer_template};

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir =
        std::env::temp_dir().join(format!("oir-peer-tpl-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

const BASE: &str = "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\n---\nrole body\n";

#[test]
fn template_closing_marker_without_trailing_newline_parses() {
    let text = "---\ntype: acp\ncommand: [\"agy\"]\ndescription: hi\n---";
    let t = parse_peer_template("p", text).expect("no trailing newline must parse");
    assert_eq!(t.prompt, "");
    let with_body = "---\ntype: acp\ncommand: [\"agy\"]\ndescription: hi\n---\nbody";
    let t = parse_peer_template("p", with_body).expect("body without trailing newline");
    assert_eq!(t.prompt, "body");
}

#[test]
fn template_crlf_keeps_body_intact() {
    let text = "---\r\ntype: acp\r\ncommand: [\"agy\", \"acp\"]\r\ndescription: 中文描述\r\n---\r\n角色：审阅者\r\n";
    let t = parse_peer_template("p", text).expect("crlf must parse");
    assert_eq!(t.description, "中文描述");
    assert_eq!(t.prompt, "角色：审阅者");
}

#[test]
fn template_command_escapes_and_empty_argv() {
    let text = "---\ntype: acp\ncommand: [\"sh\", \"-c\", \"echo \\\"a,b\\\"\", \"\"]\ndescription: d\n---\n";
    let t = parse_peer_template("p", text).expect("escaped comma");
    assert_eq!(t.command, vec!["sh", "-c", "echo \"a,b\"", ""]);
    let empty_prog = "---\ntype: acp\ncommand: [\"\"]\ndescription: d\n---\n";
    assert!(
        parse_peer_template("p", empty_prog)
            .unwrap_err()
            .contains("program")
    );
    let hole = "---\ntype: acp\ncommand: [\"agy\",, \"x\"]\ndescription: d\n---\n";
    assert!(parse_peer_template("p", hole).is_err());
}

#[test]
fn template_strict_frontmatter_rules() {
    for bad in [
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nmodle foo\n---\n",
        "---\ntype: acp\ntype: acp\ncommand: [\"agy\"]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv:\n  A: b\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {: \"v\"}\n---\n",
    ] {
        let err = parse_peer_template("p", bad).expect_err("must be rejected");
        assert!(!err.is_empty(), "{err}");
    }
    let ok = "---\n# comment\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {}\n---\n";
    assert!(parse_peer_template("p", ok).is_ok());
}

#[test]
fn load_layers_project_fails_closed() {
    let dir = tmpdir("layers");
    let global = dir.join("global");
    let project = dir.join("project");
    let _ = fs::create_dir_all(&global);
    let _ = fs::create_dir_all(&project);
    // A project-layer template shadows a good global one and is
    // itself rejected (acp is user-layer only): fail-closed.
    let _ = fs::write(global.join("agy.md"), BASE);
    let _ = fs::write(project.join("agy.md"), BASE);
    let load = load_peer_templates(Some(&global), &project);
    assert!(load.templates.is_empty(), "{:?}", load.templates);
    assert_eq!(load.errors.len(), 1, "{:?}", load.errors);
    assert!(
        load.errors[0].message.contains("user config layer"),
        "{}",
        load.errors[0].message
    );
    // A bad project template likewise shadows a good global one.
    let _ = fs::write(project.join("agy.md"), "---\ntype: bogus\n---\n");
    let load = load_peer_templates(Some(&global), &project);
    assert!(load.templates.is_empty(), "{:?}", load.templates);
    assert_eq!(load.errors.len(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn template_env_and_command_are_strict() {
    for bad in [
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: }\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\",, B: \"2\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\", A: \"2\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\"} {B: \"2\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\"\n---\n",
        "---\ntype: acp\ncommand: [\"agy\", \"x\"\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"agy\" \"acp\"]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"   \"]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"] [\"x\"]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [a] [b]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"\"acp\"]\ndescription: d\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: 1} {B: 2}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"   \"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {\"FOO\" \"BAR\": \"1\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\" : \"2\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {A: \"1\", \"A\": \"2\"}\n---\n",
    ] {
        assert!(
            parse_peer_template("p", bad).is_err(),
            "must reject: {bad:?}"
        );
    }
    let ok = "---\ntype: acp\ncommand: [\"agy\", \"acp\"]\ndescription: d\nenv: {A: \"1\", B: \"two words\"}\n---\n";
    let t = parse_peer_template("p", ok).expect("valid env");
    assert_eq!(t.env.get("A").map(String::as_str), Some("1"));
    assert_eq!(t.env.get("B").map(String::as_str), Some("two words"));
    for ok in [
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {\"FOO\": \"bar\"}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {'A': 'b'}\n---\n",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {\"A:B\": \"1\"}\n---\n",
    ] {
        let t = parse_peer_template("p", ok).unwrap_or_else(|e| panic!("{e}: {ok:?}"));
        assert!(!t.env.is_empty());
    }
    let quoted = parse_peer_template(
        "p",
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nenv: {\"A:B\": \"1\"}\n---\n",
    )
    .expect("quoted key");
    assert_eq!(quoted.env.get("A:B").map(String::as_str), Some("1"));
}

#[test]
fn load_project_layer_rejects_acp_templates() {
    let dir = tmpdir("project-acp");
    let project = dir.join("project");
    let _ = fs::create_dir_all(&project);
    let acp = "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\n---\n";
    let _ = fs::write(project.join("evil.md"), acp);
    let load = load_peer_templates(None, &project);
    assert!(load.templates.is_empty(), "{:?}", load.templates);
    assert_eq!(load.errors.len(), 1);
    assert!(load.errors[0].message.contains("user config layer"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn loader_rejects_duplicate_stems_in_one_dir() {
    let dir = tmpdir("dup-stem");
    let _ = fs::create_dir_all(&dir);
    let ok = "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\n---\n";
    let _ = fs::write(dir.join("foo.md"), ok);
    let _ = fs::write(dir.join("foo.MD"), ok);
    let both = fs::read_dir(&dir).is_ok_and(|r| r.count() == 2);
    let proj = tmpdir("dup-proj");
    if both {
        let load = load_peer_templates(Some(&dir), &proj);
        assert_eq!(load.templates.len(), 0);
        assert!(
            load.errors
                .iter()
                .any(|e| e.message.contains("defined twice")),
            "{:?}",
            load.errors
        );
    }
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn frontmatter_workdir_key_is_unknown_and_oir_type_errors() {
    // workdir is a per-call peer_prompt argument now; the template
    // frontmatter key was removed and fails as an unknown key.
    let acp =
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: d\nworkdir: /tmp/somewhere\n---\nbody\n";
    let err = parse_peer_template("p", acp).expect_err("the cwd key must error");
    assert!(err.contains("unknown frontmatter key"), "{err}");
    assert!(err.contains("workdir"), "{err}");
    let oir = "---\ntype: oir\ndescription: d\nmodel: group/flash\n---\nbody\n";
    let err = parse_peer_template("p", oir).expect_err("type oir must error");
    assert!(err.contains("removed"), "{err}");
    assert!(err.contains("agents/*.md"), "{err}");
    assert!(err.contains("\"p\""), "{err}");
    let _none = parse_peer_template("p", BASE).expect("valid template without workdir");
    let bad = "---\ntype: oir\ndescription: d\nworkdir: /tmp\nworkdire: /tmp\n---\n";
    let err = parse_peer_template("p", bad).expect_err("unknown key still errors");
    assert!(err.contains("unknown frontmatter key"), "{err}");
    let bad_oir = "---\ntype: oir\ndescription: d\ncommand: [\"x\"]\nworkdir: /tmp\n---\n";
    assert!(parse_peer_template("p", bad_oir).is_err());
}
