use super::*;
#[test]
fn hooks_matcher_table() {
    let mut matcher_spec = spec(HookEvent::AfterTool, "x".to_owned());
    for (matcher, tool, expected) in [
        ("edit|edit_notebook", "edit", true),
        ("edit|edit_notebook", "edit_notebook", true),
        ("edit|edit_notebook", "edits", false),
        ("", "anything", true),
        ("", "", true),
        ("*", "anything", true),
        ("mcp__*", "mcp__gh__issues", true),
        ("mcp__*", "xmcp__gh", false),
        ("edit+", "edit+", true),
        ("edit+", "editt", false),
    ] {
        matcher_spec.matcher = matcher.to_owned();
        let __a = matches(&matcher_spec, tool);
        assert_eq!(__a, expected, "matcher={matcher:?} tool={tool:?}");
    }
    let first_sid = format!("sid-a-{}", std::process::id());
    let second_sid = format!("sid-b-{}", std::process::id());
    assert!(mark_started(&first_sid));
    assert!(!mark_started(&first_sid));
    assert!(mark_started(&second_sid));
    let long_input = "a".repeat(400);
    let truncated = truncate_middle(&long_input, 200);
    assert!(
        truncated.len() <= 200,
        "truncated output stays within max: {}",
        truncated.len()
    );
    assert!(truncated.starts_with("aaaaaaaaaaaaaaaaaaaa"));
    assert!(truncated.ends_with("aaaaaaaaaa"));
    assert!(truncated.contains("bytes elided"));
    assert_eq!(truncate_middle("short", 30), "short");
}
