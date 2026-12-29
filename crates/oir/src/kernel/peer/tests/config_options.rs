//! apply_settings configOptions tests: live updates after
//! set_config_option and configId->id fallback.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{fixture_command, record_path, transcript_path};
use crate::kernel::peer::PeerSession;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};

fn template(record: &std::path::Path, mode: &str) -> PeerTemplate {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert(
        "FAKE_ACP_RECORD".to_owned(),
        record.to_string_lossy().into_owned(),
    );
    env.insert("FAKE_ACP_MODE".to_owned(), mode.to_owned());
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: Some("claude-haiku-5.5".to_owned()),
        effort: Some("low".to_owned()),
        mode: Some("build".to_owned()),
        description: "fake agy".to_owned(),
        workdir: None,
        env,
        prompt: "role prompt".to_owned(),
    }
}

fn applied_config_ids(record: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("method").and_then(Value::as_str) == Some("session/set_config_option"))
        .filter_map(|v| {
            v["params"]
                .get("configId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn apply_settings_uses_config_options_from_set_config_option_response() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("cfg-dynamic");
    let session = PeerSession::start(
        template(&record, "config_dynamic"),
        &std::env::temp_dir(),
        transcript_path("cfg-dynamic-t"),
    )
    .await
    .expect("start");
    assert_eq!(
        applied_config_ids(&record),
        vec!["model", "effortLevel", "mode"]
    );
    session.kill_child();
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn apply_settings_falls_back_to_id_when_config_id_is_null() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("cfg-null-id");
    let session = PeerSession::start(
        template(&record, "config_null_id"),
        &std::env::temp_dir(),
        transcript_path("cfg-null-id-t"),
    )
    .await
    .expect("start");
    assert_eq!(
        applied_config_ids(&record),
        vec!["model", "effortLevel", "mode"]
    );
    session.kill_child();
}
