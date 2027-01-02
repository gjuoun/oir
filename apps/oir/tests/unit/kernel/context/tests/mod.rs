use super::*;
mod compaction;
mod images;
mod retain;
use crate::kernel::mcp::tests::fixtures::event_tokens as ev;
fn user(text: &str) -> Event {
    ev(kind::USER, &format!(r#"{{"text":"{text}"}}"#), 0, 0)
}
fn ev_id(id: i64, kind: &str, payload: &str) -> Event {
    let mut e = ev(kind, payload, 0, 0);
    e.id = id;
    e
}
fn user_id(id: i64, text: &str) -> Event {
    let mut e = user(text);
    e.id = id;
    e
}
fn asst_id(id: i64) -> Event {
    ev_id(id, kind::ASSISTANT, r#"{"content":[]}"#)
}
fn compaction_id(id: i64, keep_from: i64) -> Event {
    let payload = format!(r#"{{"summary":"s","keep_from":{keep_from}}}"#);
    ev_id(id, kind::COMPACTION, &payload)
}
#[test]
fn context_cases() {
    let one = vec![user("hello")];
    let mut two = one.clone();
    let body = "a much longer tool result body here";
    let result = format!(r#"{{"tool_use_id":"t1","content":"{body}","is_error":false}}"#);
    two.push(ev(kind::TOOL_RESULT, &result, 0, 0));
    let e1 = estimate_tokens(&one);
    let e2 = estimate_tokens(&two);
    assert!(e1 > 0, "non-empty estimate");
    assert!(e2 > e1, "estimate grows: {e1} -> {e2}");
    assert_eq!(estimate_tokens(&[]), 0);
    let __a0 = r#"{"content":[{"type":"text","text":"hi"}]}"#;
    let hi = ev(kind::ASSISTANT, __a0, 100, 23);
    let events = vec![
        user("ignored preamble that is quite long long long long"),
        hi,
        user("next question"),
    ];
    let est = estimate_tokens(&events);
    assert!(est >= 123, "anchored on tokens_in+tokens_out: {est}");
    assert!(est < 200, "preamble not double-counted: {est}");
    for (est, thr, expected) in [
        (400_000, 400_000, true),
        (400_001, 400_000, true),
        (399_999, 400_000, false),
        (10, 0, false),
    ] {
        assert_eq!(over_threshold(est, thr), expected, "over({est}, {thr})");
    }
    // Unknown window: derived threshold is 0 and the predicate never fires.
    let t = threshold(0, 16_384);
    let __a = !over_threshold(i64::MAX, t);
    assert!(__a, "unknown window disables compaction");
    // Default model: fires at the derived point, not before.
    let t = threshold(128_000, 16_384);
    assert!(!over_threshold(t - 1, t));
    assert!(over_threshold(t, t));
    for (w, o, e) in [
        (100_000, 32_000, 57_800),
        (2_000, 1_000, 850),
        (2_000, 2_000, 1_700),
        (2_000, 9_999, 1_700),
        (10, 0, 8),
        (0, 0, 0),
        (0, 16_384, 0),
        (-1, 16_384, 0),
        (1_048_576, 384_000, 332_288),
        (200_000, 16_384, 137_712),
        (128_000, 16_384, 83_712),
        (128_000, 0, 96_000),
        (64_000, 0, 54_400),
        (8_000, 0, 6_800),
        (1_024, 0, 870),
        (SMALL_WINDOW_LIMIT, 0, 256_000),
        (SMALL_WINDOW_LIMIT - 1, 0, 383_999),
    ] {
        assert_eq!(threshold(w, o), e, "threshold({w}, {o})");
    }
    for (w, b, e) in [
        (100, 1_000, 12),
        (1_000, 100, 25),
        (1_000_000, 1_000_000, KEEP_TOKENS),
        (0, 100, 0),
    ] {
        assert_eq!(keep_budget(w, b), e, "keep_budget({w}, {b})");
    }
    let path = vec![user_id(1, "first"), asst_id(2), compaction_id(3, 2)];
    let __a = visible(&path);
    let __b = Visible {
        compaction: Some(2),
        start: 1,
    };
    assert_eq!(__a, __b);
    let missing = vec![
        user_id(1, "first"),
        compaction_id(3, 999),
        user_id(4, "after"),
    ];
    let __a = visible(&missing);
    let __b = Visible {
        compaction: Some(1),
        start: 2,
    };
    assert_eq!(__a, __b);
    let __a = visible(&path[..2]);
    let __b = Visible {
        compaction: None,
        start: 0,
    };
    assert_eq!(__a, __b);
    let big = "y".repeat(1600);
    let result = format!(r#"{{"tool_use_id":"t","content":"{big}"}}"#);
    let path = vec![
        user_id(1, "first"),
        asst_id(2),
        ev_id(5, kind::TOOL_RESULT, &result),
        asst_id(6),
        ev_id(7, kind::TOOL_RESULT, &result),
    ];
    assert_eq!(choose_cut(&path, 0, 10), 3, "tight budget keeps last turn");
    let __m = "room for one more round lands on an assistant boundary, not a tool_result";
    assert_eq!(choose_cut(&path, 0, 818), 1, "{__m}");
    let __a = choose_cut(&path, 3, 100_000);
    assert_eq!(__a, 3, "never before the current context start");
    let __a = minimal_cut(&path[..1], 0);
    assert_eq!(__a, 0, "user kept before any model turn");
}
