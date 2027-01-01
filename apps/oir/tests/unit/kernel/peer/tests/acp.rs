//! ACP reader helpers and the fake-ACP handshake probe.
use super::super::acp_error::response_error;
use super::super::acp_reader::allow_option_id;
use super::{env_with, fixture_command, record_path};
use crate::kernel::peer::AcpConn;
use serde_json::json;
use std::time::Duration;
#[test]
fn allow_option_id_picks_kiro_allow_always_over_allow_once() {
    // kiro v3 request_permission frame (report evidence 2 / task):
    // [{accept, allow_once}, {always-accept, allow_always}, ...]
    let params = json!({
        "options":[
            {"optionId":"accept","kind":"allow_once"},
            {"optionId":"always-accept","kind":"allow_always"},
            {"optionId":"reject","kind":"reject_once"}
        ]
    });
    assert_eq!(allow_option_id(&params).as_deref(), Some("always-accept"));
    let once = json!({"options": [{"optionId": "accept", "kind": "allow_once"}]});
    assert_eq!(allow_option_id(&once).as_deref(), Some("accept"));
    let deny = json!({"options": [{"optionId": "reject", "kind": "reject_once"}]});
    assert_eq!(allow_option_id(&deny), None);
    assert_eq!(allow_option_id(&json!({})), None);
}
#[test]
fn response_error_surfaces_details_and_skips_missing_or_blank() {
    let details =
        json!({"message":"Internal error","data":{"details":"no persistence classification"}});
    let __a = response_error(&details);
    assert_eq!(__a, "Internal error: no persistence classification");
    assert_eq!(response_error(&json!({ "message": "plain" })), "plain");
    let __a = response_error(&json!({ "message": "plain", "data": null }));
    assert_eq!(__a, "plain");
    let __a = response_error(&json!({ "message": "m", "data": { "details": "" } }));
    assert_eq!(__a, "m");
    let blank = json!({ "message": "m", "data": { "details": "  \n " } });
    assert_eq!(response_error(&blank), "m");
    // Non-string, non-details data is still rendered (bounded).
    let coded = json!({ "message": "m", "data": { "code": 7 } });
    assert_eq!(response_error(&coded), "m: {\"code\":7}");
    let err = json!({"message":" \u{1b}[31mboom\u{7} ","data":{"details":"line1\rline2\u{0}"}});
    assert_eq!(response_error(&err), "[31mboom: line1line2");
    let __a = response_error(&json!({ "message": "   " }));
    assert_eq!(__a, "peer request failed");
    let long =
        json!({ "message": "m", "data": { "details": format!("\u{1b}{}", "D".repeat(1200)) } });
    let out = response_error(&long);
    assert_eq!(out.chars().filter(|c| *c == 'D').count(), 1000);
    assert!(!out.contains('\u{1b}'));
    // Control-only text collapses to empty before the emptiness checks.
    let ctl = json!({ "message": "\u{1b}\u{7}" });
    assert_eq!(response_error(&ctl), "peer request failed");
    let ctl_details = json!({ "message": "m", "data": { "details": "\u{0}  \u{0}" } });
    assert_eq!(response_error(&ctl_details), "m");
    // Blank-after-cleaning details fall back to the rest of data.
    let blank_details = json!({ "message": "m", "data": { "details": "\u{1b}", "code": 7 } });
    let __a = response_error(&blank_details);
    assert_eq!(__a, "m: {\"code\":7,\"details\":\"\\u001b\"}");
    // Leading whitespace is skipped before the 1000-char cap, so a
    // whitespace-padded error still surfaces its real message.
    let padded = format!("{}{}", " ".repeat(1200), "boom");
    let padded_err = json!({ "message": padded });
    assert_eq!(response_error(&padded_err), "boom");
    let padded_details = json!({ "message": "m", "data": { "details": padded, "code": 7 } });
    assert_eq!(response_error(&padded_details), "m: boom");
    // C1 controls are dropped like C0.
    let c1 = json!({ "message": "a\u{9b}b" });
    assert_eq!(response_error(&c1), "ab");
    let c1_details = json!({ "message": "m", "data": { "details": "x\u{9b}y" } });
    assert_eq!(response_error(&c1_details), "m: xy");
    let err = json!({"message":"M" .repeat(5000),"data":{"details":"D" .repeat(5000)}});
    let out = response_error(&err);
    assert_eq!(out.chars().filter(|c| *c == 'M').count(), 1000);
    assert_eq!(out.chars().filter(|c| *c == 'D').count(), 1000);
    let non_string = json!({"message":"m","data":{"details":{"blob":"X" .repeat(100_000)}}});
    let out = response_error(&non_string);
    assert!(out.len() <= 1100, "{}", out.len());
    assert!(out.starts_with("m: {"), "{out}");
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_acp_probe_handshake() {
    let _gate = super::job_gate("gate");
    let record = record_path("probe");
    let __a0 = &fixture_command();
    let __a1 = &env_with("FAKE_ACP_RECORD", &record);
    let conn = AcpConn::spawn(__a0, __a1, &std::env::temp_dir(), None).expect("spawn fixture");
    let __g0 = tokio::time::timeout(Duration::from_secs(10), conn.initialize()).await;
    let init = __g0.expect("initialize timed out").expect("initialize");
    assert_eq!(init["protocolVersion"], 1);
    let (sid, _opts) = tokio::time::timeout(
        Duration::from_secs(10),
        conn.new_session(&std::env::temp_dir(), &[]),
    )
    .await
    .expect("session/new timed out")
    .expect("session/new");
    assert_eq!(sid, "fake-acp-1");
    let (result, updates) = tokio::time::timeout(
        Duration::from_secs(10),
        conn.prompt(&sid, &["role prompt".to_owned(), "do task".to_owned()]),
    )
    .await
    .expect("prompt timed out")
    .expect("prompt");
    assert_eq!(result["stopReason"], "end_turn");
    let __g0 = updates.iter();
    let __g1 = __g0.filter_map(|u| u["params"]["update"]["content"]["text"].as_str());
    let joined: String = __g1.collect();
    let __a = joined.contains("FAKE-REPORT:do task");
    assert!(__a, "updates: {updates:?}");
    conn.cancel(&sid).await.expect("cancel");
    for _ in 0..100 {
        let log = std::fs::read_to_string(&record).unwrap_or_default();
        if log.contains("\"session/cancel\"") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    conn.kill_child();
    let log = std::fs::read_to_string(&record).expect("record file");
    for needle in [
        "\"initialize\"",
        "\"session/new\"",
        "\"session/prompt\"",
        "\"session/cancel\"",
        "\"permission_response\"",
        "\"allow_always\"",
    ] {
        assert!(log.contains(needle), "record missing {needle}: {log}");
    }
}
