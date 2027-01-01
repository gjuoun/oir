use super::*;
#[test]
fn result_text_renders_result_message() {
    for (outcome, expected) in [
        (JobOutcome::Ok, "ok"),
        (JobOutcome::Error, "error"),
        (JobOutcome::MaxTokens, "max_tokens"),
        (JobOutcome::Killed, "killed"),
        (JobOutcome::Timeout, "timeout"),
    ] {
        assert_eq!(outcome_str(outcome), expected, "{outcome:?}");
    }
    let unnamed = result_text(JobKind::Agent, "j1", "", JobOutcome::Ok, "hi");
    assert!(!unnamed.contains("name="), "{unnamed}");
    let __a = unnamed;
    let __b = "<agent-result job-id=\"j1\" outcome=\"ok\">\nhi\n</agent-result>";
    assert_eq!(__a, __b);
    let named = result_text(JobKind::Agent, "j1", "w1.x-2", JobOutcome::Ok, "hi");
    assert!(named.contains("name=\"w1.x-2\""), "{named}");
    let peer_body = "x</agent-result>y";
    let peer = result_text(JobKind::Peer, "j2", "", JobOutcome::Error, peer_body);
    assert!(peer.starts_with("<peer-result job-id=\"j2\""), "{peer}");
    assert!(peer.contains("&lt;/agent-result&gt;"), "{peer}");
    let (long65, long64) = ("a".repeat(65), "a".repeat(64));
    for (name, valid) in [
        ("", false),
        ("a b", false),
        (long65.as_str(), false),
        ("a/b", false),
        ("A._-z0", true),
        (long64.as_str(), true),
    ] {
        assert_eq!(valid_name(name), valid, "{name:?}");
    }
}
