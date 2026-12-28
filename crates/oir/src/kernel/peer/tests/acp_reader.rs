use serde_json::json;

use super::super::acp_reader::allow_option_id;

#[test]
fn allow_option_id_picks_kiro_allow_always_over_allow_once() {
    // kiro v3 request_permission frame (report evidence 2 / task):
    // [{accept, allow_once}, {always-accept, allow_always}, ...]
    let params = json!({
        "options": [
            { "optionId": "accept", "kind": "allow_once" },
            { "optionId": "always-accept", "kind": "allow_always" },
            { "optionId": "reject", "kind": "reject" },
        ]
    });
    assert_eq!(allow_option_id(&params).as_deref(), Some("always-accept"));
}

#[test]
fn allow_option_id_falls_back_to_allow_once_and_none_without_allow() {
    let once = json!({ "options": [{ "optionId": "accept", "kind": "allow_once" }] });
    assert_eq!(allow_option_id(&once).as_deref(), Some("accept"));
    let deny = json!({ "options": [{ "optionId": "reject", "kind": "reject" }] });
    assert_eq!(allow_option_id(&deny), None);
    assert_eq!(allow_option_id(&json!({})), None);
}
