use super::*;

#[test]
fn hooks_matcher_table() {
    let mut h = spec(HookEvent::AfterTool, "x".to_owned());
    h.matcher = "edit|edit_notebook".to_owned();
    assert!(matches(&h, "edit"));
    assert!(matches(&h, "edit_notebook"));
    assert!(!matches(&h, "edits"));
    h.matcher = String::new();
    assert!(matches(&h, "anything"));
    assert!(matches(&h, ""));
    h.matcher = "*".to_owned();
    assert!(matches(&h, "anything"));
    h.matcher = "mcp__*".to_owned();
    assert!(matches(&h, "mcp__gh__issues"));
    assert!(!matches(&h, "xmcp__gh"));
    h.matcher = "edit+".to_owned();
    assert!(matches(&h, "edit+"));
    assert!(!matches(&h, "editt"));
}

#[test]
fn hooks_mark_started_once_per_sid() {
    let a = format!("sid-a-{}", std::process::id());
    let b = format!("sid-b-{}", std::process::id());
    assert!(mark_started(&a));
    assert!(!mark_started(&a));
    assert!(mark_started(&b));
}

#[test]
fn hooks_truncate_middle_keeps_ends() {
    let s = "a".repeat(400);
    let t = truncate_middle(&s, 200);
    assert!(
        t.len() <= 200,
        "truncated output stays within max: {}",
        t.len()
    );
    assert!(t.starts_with("aaaaaaaaaaaaaaaaaaaa"));
    assert!(t.ends_with("aaaaaaaaaa"));
    assert!(t.contains("bytes elided"));
    assert_eq!(truncate_middle("short", 30), "short");
}
