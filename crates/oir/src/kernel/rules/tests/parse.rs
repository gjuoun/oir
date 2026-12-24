use super::super::{
    Call, Effect, Kind, ParseError, Rules, command_matches, has_file_redirect, has_substitution,
    parse, split_command,
};
use super::shell_call;

#[test]
fn rules_parse_bare_tool() {
    let rule = parse(Effect::Allow, "bash").unwrap();
    assert_eq!(rule.effect, Effect::Allow);
    assert_eq!(rule.tool, "bash");
    assert_eq!(rule.spec, None);
    assert_eq!(rule.text, "bash");
    assert!(rule.trusted);
}

#[test]
fn rules_parse_spec_trimmed() {
    let rule = parse(Effect::Ask, "bash( git status * )").unwrap();
    assert_eq!(rule.effect, Effect::Ask);
    assert_eq!(rule.tool, "bash");
    assert_eq!(rule.spec.as_deref(), Some("git status *"));
    assert_eq!(rule.text, "bash( git status * )");
}

#[test]
fn rules_parse_rejects_unterminated() {
    assert_eq!(
        parse(Effect::Allow, "bash(x"),
        Err(ParseError::Unterminated)
    );
}

#[test]
fn rules_parse_rejects_empty() {
    assert_eq!(parse(Effect::Allow, "   "), Err(ParseError::Empty));
}

#[test]
fn rules_command_matches() {
    assert!(command_matches("git status *", "git status"));
    assert!(command_matches("git status *", "git status --short"));
    assert!(!command_matches("git status *", "git statusx"));
    assert!(command_matches("npm run test:*", "npm run test"));
    assert!(command_matches("npm run test:*", "npm run test -- -w"));
    assert!(!command_matches("npm run test:*", "npm run tests"));
    assert!(command_matches("rm -rf *", "rm -rf /"));
    assert!(command_matches("ls", "ls"));
    assert!(!command_matches("ls", "ls -la"));
}

#[test]
fn rules_split_command() {
    let parts = split_command("cd x && make 2>&1 | tail -5; echo 'a;b' || true");
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[1], "make 2>&1");
    assert_eq!(parts[3], "echo 'a;b'");
    assert!(has_substitution("echo $(whoami)"));
    assert!(has_substitution("echo `id`"));
    assert!(!has_substitution("echo '$(x)'"));
    assert!(has_file_redirect("git status > ~/.bashrc"));
    assert!(!has_file_redirect("git status 2>&1 >/dev/null"));
}

#[test]
fn rules_decide_matrix() {
    let mut rules = Rules::default();
    let cfg = serde_json::json!({
        "allow": ["bash(git status *)", "bash(ls *)", "edit(src/**)", "web_fetch(domain:docs.rs)", "mcp__gh__*"],
        "ask": ["bash(git push *)"],
        "deny": ["bash(rm -rf *)", "read(.env)"]
    });
    assert!(rules.add_config(&cfg, true, None).is_ok());

    assert_eq!(
        rules.decide(&shell_call("git status")).map(|r| r.effect),
        Some(Effect::Allow)
    );
    assert_eq!(
        rules
            .decide(&shell_call("git status && ls -la"))
            .map(|r| r.effect),
        Some(Effect::Allow)
    );
    assert!(rules.decide(&shell_call("git status && curl x")).is_none());
    assert!(rules.decide(&shell_call("git status $(curl x)")).is_none());
    assert_eq!(
        rules
            .decide(&shell_call("ls && rm -rf /"))
            .map(|r| r.effect),
        Some(Effect::Deny)
    );
    assert!(
        rules
            .decide(&shell_call("git status > ~/.bashrc"))
            .is_none()
    );
    assert_eq!(
        rules
            .decide(&shell_call("git status 2>&1 >/dev/null"))
            .map(|r| r.effect),
        Some(Effect::Allow)
    );
    assert_eq!(
        rules
            .decide(&shell_call("git push origin main"))
            .map(|r| r.effect),
        Some(Effect::Ask)
    );

    let write = Call {
        tool: "write",
        kind: Kind::Path,
        subject: "/w/src/a/b.rs",
        cwd: "/w",
        home: "",
    };
    assert_eq!(rules.decide(&write).map(|r| r.effect), Some(Effect::Allow));

    let outside = Call {
        tool: "edit",
        kind: Kind::Path,
        subject: "/w/build.rs",
        cwd: "/w",
        home: "",
    };
    assert!(rules.decide(&outside).is_none());

    let env_read = Call {
        tool: "read",
        kind: Kind::Path,
        subject: "/w/.env",
        cwd: "/w",
        home: "",
    };
    assert_eq!(
        rules.decide(&env_read).map(|r| r.effect),
        Some(Effect::Deny)
    );

    let url = Call {
        tool: "web_fetch",
        kind: Kind::Url,
        subject: "https://docs.rs/x",
        cwd: "",
        home: "",
    };
    assert_eq!(rules.decide(&url).map(|r| r.effect), Some(Effect::Allow));

    let mcp = Call {
        tool: "mcp__gh__issues",
        kind: Kind::Other,
        subject: "",
        cwd: "",
        home: "",
    };
    assert_eq!(rules.decide(&mcp).map(|r| r.effect), Some(Effect::Allow));

    let bad = serde_json::json!({ "allow": ["bash(x"] });
    assert_eq!(
        rules.add_config(&bad, true, None),
        Err("bash(x".to_string())
    );
}

#[test]
fn rules_decide_compound_shell() {
    let mut rules = Rules::default();
    rules.add(parse(Effect::Allow, "bash(git status *)").unwrap());
    rules.add(parse(Effect::Allow, "bash(ls *)").unwrap());
    rules.add(parse(Effect::Deny, "bash(rm -rf *)").unwrap());

    assert_eq!(
        rules
            .decide(&shell_call("git status && ls -la"))
            .map(|r| r.effect),
        Some(Effect::Allow)
    );
    assert!(rules.decide(&shell_call("git status && echo hi")).is_none());
    assert_eq!(
        rules
            .decide(&shell_call("ls && rm -rf /"))
            .map(|r| r.effect),
        Some(Effect::Deny)
    );
}
