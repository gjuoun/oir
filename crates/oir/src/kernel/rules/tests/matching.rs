use std::path::Path;

use super::super::{Call, Effect, Kind, Rules, absolutize, broad_shell, parse, suggest};
use super::shell_call;

#[test]
fn rules_path_glob_star_stops_at_slash() {
    let mut rules = Rules::default();
    rules.add(parse(Effect::Allow, "edit(src/*)").unwrap());
    let single = Call {
        tool: "write",
        kind: Kind::Path,
        subject: "/w/src/a.rs",
        cwd: "/w",
        home: "",
    };
    let nested = Call {
        tool: "write",
        kind: Kind::Path,
        subject: "/w/src/a/b.rs",
        cwd: "/w",
        home: "",
    };
    assert!(rules.decide(&single).is_some());
    assert!(rules.decide(&nested).is_none());

    rules.add(parse(Effect::Allow, "edit(src/**)").unwrap());
    assert!(rules.decide(&single).is_some());
    assert!(rules.decide(&nested).is_some());

    let mut based = Rules::default();
    let cfg = serde_json::json!({ "allow": ["edit(src/**)"] });
    assert!(based.add_config(&cfg, true, Some(Path::new("/w"))).is_ok());
    let elsewhere = Call {
        tool: "write",
        kind: Kind::Path,
        subject: "/w/src/a.rs",
        cwd: "/elsewhere",
        home: "",
    };
    assert!(based.decide(&elsewhere).is_some());
    assert_eq!(absolutize("edit(src/**)", "/w"), "edit(/w/src/**)");
    assert_eq!(absolutize("bash(ls *)", "/w"), "bash(ls *)");
}

#[test]
fn rules_suggest() {
    let suggested = suggest(&shell_call("FOO=1 zig build test && ls -la"));
    assert_eq!(suggested.len(), 2);
    assert_eq!(suggested[0], "bash(zig build *)");
    assert_eq!(suggested[1], "bash(ls *)");

    let file = Call {
        tool: "write",
        kind: Kind::Path,
        subject: "/w/src/x.zig",
        cwd: "/w",
        home: "",
    };
    assert_eq!(suggest(&file), vec!["edit(src/**)".to_string()]);

    let top = Call {
        tool: "edit",
        kind: Kind::Path,
        subject: "/w/README.md",
        cwd: "/w",
        home: "",
    };
    assert_eq!(suggest(&top), vec!["edit(*)".to_string()]);

    assert_eq!(
        suggest(&shell_call("x $(y)")),
        [] as [std::string::String; 0]
    );
    for cmd in [
        "python -c 'import os'",
        "env FOO=1 rm -rf /",
        "sudo ls",
        "find . -exec rm {} +",
        "ls | xargs rm",
        "git status > out.txt",
        "bash x.sh",
        "git -c core.pager=x log",
    ] {
        assert!(suggest(&shell_call(cmd)).is_empty(), "command: {cmd}");
    }
    assert_eq!(
        suggest(&shell_call("git status 2>&1")),
        vec!["bash(git status *)".to_string()]
    );
}

#[test]
fn rules_broad_shell() {
    for spec in [
        "bash",
        "bash(*)",
        "bash(python *)",
        "bash(python3:*)",
        "bash(timeout *)",
        "bash(git *)",
        "bash(npm run *)",
        "bash(* --version)",
    ] {
        let rule = parse(Effect::Allow, spec).unwrap();
        assert!(broad_shell(&rule), "expected broad: {spec}");
    }
    for spec in [
        "bash(npm test)",
        "bash(git status *)",
        "bash(zig build *)",
        "edit(*)",
    ] {
        let rule = parse(Effect::Allow, spec).unwrap();
        assert!(!broad_shell(&rule), "expected narrow: {spec}");
    }
}
