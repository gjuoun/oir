use super::*;

mod compaction;
mod images;

fn ev(kind: &str, payload: &str, tokens_in: i64, tokens_out: i64) -> Event {
    Event {
        id: String::new(),
        parent_id: String::new(),
        session_id: "s1".to_owned(),
        ts_ns: 0,
        kind: kind.to_owned(),
        plugin_id: String::new(),
        tokens_in,
        tokens_out,
        tainted: false,
        payload: payload.to_owned(),
    }
}

fn user(text: &str) -> Event {
    ev(kind::USER, &format!(r#"{{"text":"{text}"}}"#), 0, 0)
}

#[test]
fn context_estimate_grows_with_path() {
    let one = vec![user("hello")];
    let mut two = one.clone();
    two.push(ev(
        kind::TOOL_RESULT,
        r#"{"tool_use_id":"t1","content":"a much longer tool result body here","is_error":false}"#,
        0,
        0,
    ));
    let e1 = estimate_tokens(&one);
    let e2 = estimate_tokens(&two);
    assert!(e1 > 0, "non-empty estimate");
    assert!(e2 > e1, "estimate grows: {e1} -> {e2}");
    assert_eq!(estimate_tokens(&[]), 0);
}

#[test]
fn context_estimate_anchors_on_last_usage() {
    let events = vec![
        user("ignored preamble that is quite long long long long"),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"hi"}]}"#,
            100,
            23,
        ),
        user("next question"),
    ];
    let est = estimate_tokens(&events);
    assert!(est >= 123, "anchored on tokens_in+tokens_out: {est}");
    assert!(est < 200, "preamble not double-counted: {est}");
}

#[test]
fn context_threshold_predicate() {
    assert!(over_threshold(400_000, 400_000));
    assert!(over_threshold(400_001, 400_000));
    assert!(!over_threshold(399_999, 400_000));
    assert!(!over_threshold(10, 0), "zero threshold disables");
}

fn ev_id(id: &str, kind: &str, payload: &str) -> Event {
    let mut e = ev(kind, payload, 0, 0);
    e.id = id.to_owned();
    e
}

#[test]
fn context_visible_follows_keep_from() {
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id("a1", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id(
            "c1",
            kind::COMPACTION,
            r#"{"summary":"s","keep_from":"a1"}"#,
        ),
    ];
    assert_eq!(
        visible(&path),
        Visible {
            compaction: Some(2),
            start: 1
        }
    );

    let missing = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id(
            "c1",
            kind::COMPACTION,
            r#"{"summary":"s","keep_from":"nope"}"#,
        ),
        ev_id("u2", kind::USER, r#"{"text":"after"}"#),
    ];
    assert_eq!(
        visible(&missing),
        Visible {
            compaction: Some(1),
            start: 2
        }
    );
    assert_eq!(
        visible(&path[..2]),
        Visible {
            compaction: None,
            start: 0
        }
    );
}

#[test]
fn context_choose_cut_keeps_last_turn() {
    let big = "y".repeat(1600);
    let result = format!(r#"{{"tool_use_id":"t","content":"{big}"}}"#);
    let path = vec![
        ev_id("u1", kind::USER, r#"{"text":"first"}"#),
        ev_id("a1", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id("r1", kind::TOOL_RESULT, &result),
        ev_id("a2", kind::ASSISTANT, r#"{"content":[]}"#),
        ev_id("r2", kind::TOOL_RESULT, &result),
    ];
    assert_eq!(choose_cut(&path, 0, 10), 3, "tight budget keeps last turn");
    assert_eq!(
        choose_cut(&path, 0, 818),
        1,
        "room for one more round lands on an assistant boundary, not a tool_result"
    );
    assert_eq!(
        choose_cut(&path, 3, 100_000),
        3,
        "never before the current context start"
    );
    assert_eq!(
        minimal_cut(&path[..1], 0),
        0,
        "user kept before any model turn"
    );
}

#[test]
fn context_keep_budget_caps() {
    assert_eq!(keep_budget(100, 1_000), 12);
    assert_eq!(keep_budget(1_000, 100), 25);
    assert_eq!(keep_budget(1_000_000, 1_000_000), KEEP_TOKENS);
    assert_eq!(keep_budget(0, 100), 0);
}

#[test]
fn context_threshold_reduces_to_window() {
    // The output cap is reserved before the ratio applies.
    assert_eq!(threshold(100_000, 32_000), 57_800);
    assert_eq!(threshold(2_000, 1_000), 850);
    // An output cap at or above the window leaves the whole window as budget.
    assert_eq!(threshold(2_000, 2_000), 1_700);
    assert_eq!(threshold(2_000, 9_999), 1_700);
    // Tiny windows: the floor saturates at the 85% cap.
    assert_eq!(threshold(10, 0), 8);
}

#[test]
fn context_threshold_derived_predicate() {
    // Unknown window: the derived threshold is 0 and the predicate never fires.
    let t = threshold(0, 16_384);
    assert!(
        !over_threshold(i64::MAX, t),
        "unknown window disables compaction"
    );
    // Default model: fires at the derived point, not before.
    let t = threshold(128_000, 16_384);
    assert!(!over_threshold(t - 1, t));
    assert!(over_threshold(t, t));
}

#[test]
fn context_threshold_derived() {
    // Unknown window (0): compaction stays disabled.
    assert_eq!(threshold(0, 0), 0);
    assert_eq!(threshold(0, 16_384), 0);
    assert_eq!(threshold(-1, 16_384), 0);
    // 1M window with 384k output: large tier (50%) of what remains after the reserve.
    assert_eq!(threshold(1_048_576, 384_000), 332_288);
    // 200k window, 16k output: small tier (75%).
    assert_eq!(threshold(200_000, 16_384), 137_712);
    // Default model (128k, 16k output): 75% of 111,616.
    assert_eq!(threshold(128_000, 16_384), 83_712);
    assert_eq!(threshold(128_000, 0), 96_000);
    // 64k window: 75% is 48,000 but the 64k floor is capped at 85% -> 54,400.
    assert_eq!(threshold(64_000, 0), 54_400);
    // 8k window: floor saturates at the 85% cap.
    assert_eq!(threshold(8_000, 0), 6_800);
    // Tiny window for the turn tests: 1024 -> cap 870.
    assert_eq!(threshold(1_024, 0), 870);
    // Tier boundary: at 512k the large ratio applies.
    assert_eq!(threshold(SMALL_WINDOW_LIMIT, 0), 256_000);
    assert_eq!(threshold(SMALL_WINDOW_LIMIT - 1, 0), 383_999);
}
