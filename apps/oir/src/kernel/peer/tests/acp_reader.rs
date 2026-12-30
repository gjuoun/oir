use serde_json::json;

use super::super::acp_error::response_error;
use super::super::acp_reader::allow_option_id;

#[test]
fn allow_option_id_picks_kiro_allow_always_over_allow_once() {
    // kiro v3 request_permission frame (report evidence 2 / task):
    // [{accept, allow_once}, {always-accept, allow_always}, ...]
    let params = json!({
        "options": [
            { "optionId": "accept", "kind": "allow_once" },
            { "optionId": "always-accept", "kind": "allow_always" },
            { "optionId": "reject", "kind": "reject_once" },
        ]
    });
    assert_eq!(allow_option_id(&params).as_deref(), Some("always-accept"));
}

#[test]
fn allow_option_id_falls_back_to_allow_once_and_none_without_allow() {
    let once = json!({ "options": [{ "optionId": "accept", "kind": "allow_once" }] });
    assert_eq!(allow_option_id(&once).as_deref(), Some("accept"));
    let deny = json!({ "options": [{ "optionId": "reject", "kind": "reject_once" }] });
    assert_eq!(allow_option_id(&deny), None);
    assert_eq!(allow_option_id(&json!({})), None);
}

#[test]
fn response_error_surfaces_details_and_skips_missing_or_blank() {
    let details = json!({
        "message": "Internal error",
        "data": { "details": "no persistence classification" }
    });
    assert_eq!(
        response_error(&details),
        "Internal error: no persistence classification"
    );
    assert_eq!(response_error(&json!({ "message": "plain" })), "plain");
    assert_eq!(
        response_error(&json!({ "message": "plain", "data": null })),
        "plain"
    );
    assert_eq!(
        response_error(&json!({ "message": "m", "data": { "details": "" } })),
        "m"
    );
    assert_eq!(
        response_error(&json!({ "message": "m", "data": { "details": "  \n " } })),
        "m"
    );
    // Non-string, non-details data is still rendered (bounded).
    let coded = json!({ "message": "m", "data": { "code": 7 } });
    assert_eq!(response_error(&coded), "m: {\"code\":7}");
}

#[test]
fn response_error_strips_controls_and_blank_message_falls_back() {
    let err = json!({
        "message": " \u{1b}[31mboom\u{7} ",
        "data": { "details": "line1\rline2\u{0}" }
    });
    assert_eq!(response_error(&err), "[31mboom: line1line2");
    assert_eq!(
        response_error(&json!({ "message": "   " })),
        "peer request failed"
    );
    let long =
        json!({ "message": "m", "data": { "details": format!("\u{1b}{}", "D".repeat(1200)) } });
    let out = response_error(&long);
    assert_eq!(out.chars().filter(|c| *c == 'D').count(), 1000);
    assert!(!out.contains('\u{1b}'));
    // Control-only text collapses to empty before the emptiness checks.
    assert_eq!(
        response_error(&json!({ "message": "\u{1b}\u{7}" })),
        "peer request failed"
    );
    assert_eq!(
        response_error(&json!({ "message": "m", "data": { "details": "\u{0}  \u{0}" } })),
        "m"
    );
    // Blank-after-cleaning details fall back to the rest of data.
    assert_eq!(
        response_error(&json!({ "message": "m", "data": { "details": "\u{1b}", "code": 7 } })),
        "m: {\"code\":7,\"details\":\"\\u001b\"}"
    );
    // Leading whitespace is skipped before the 1000-char cap, so a
    // whitespace-padded error still surfaces its real message.
    let padded = format!("{}{}", " ".repeat(1200), "boom");
    assert_eq!(response_error(&json!({ "message": padded })), "boom");
    assert_eq!(
        response_error(&json!({
            "message": "m",
            "data": { "details": padded, "code": 7 }
        })),
        "m: boom"
    );
    // C1 controls are dropped like C0.
    assert_eq!(response_error(&json!({ "message": "a\u{9b}b" })), "ab");
    assert_eq!(
        response_error(&json!({ "message": "m", "data": { "details": "x\u{9b}y" } })),
        "m: xy"
    );
}

#[test]
fn response_error_bounds_message_and_detail_serialization() {
    let err = json!({
        "message": "M".repeat(5000),
        "data": { "details": "D".repeat(5000) }
    });
    let out = response_error(&err);
    assert_eq!(out.chars().filter(|c| *c == 'M').count(), 1000);
    assert_eq!(out.chars().filter(|c| *c == 'D').count(), 1000);
    let non_string = json!({
        "message": "m",
        "data": { "details": { "blob": "X".repeat(100_000) } }
    });
    let out = response_error(&non_string);
    assert!(out.len() <= 1100, "{}", out.len());
    assert!(out.starts_with("m: {"), "{out}");
}
