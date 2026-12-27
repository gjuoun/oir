//! Step 3 lifecycle tests against the fake ACP fixture variants.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::{fixture_command, record_path};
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
        model: Some("gemini-helium-low".to_owned()),
        effort: Some("high".to_owned()),
        mode: Some("build".to_owned()),
        description: "fake agy".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}

fn transcript(tag: &str) -> std::path::PathBuf {
    record_path(tag).with_extension("transcript.jsonl")
}

fn read_record(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_set_model_and_first_prompt_shape() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("lc-set-model");
    let path = transcript("lc-set-model-t");
    let mut session = PeerSession::start(
        template(&record, "set_model"),
        &std::env::temp_dir(),
        path.clone(),
    )
    .await
    .expect("start");
    let log = read_record(&record);
    assert!(log.contains("\"session/set_model\""), "{log}");
    assert!(log.contains("gemini-helium-low"), "{log}");
    assert!(!log.contains("session/set_config_option"), "{log}");
    let out = session
        .prompt_task("hello task", &CancellationToken::new())
        .await
        .expect("prompt");
    assert_eq!(out.status, "completed");
    assert!(out.report.contains("FAKE-REPORT:hello task"), "{out:?}");
    assert_eq!(out.usage["input_tokens"], 11);
    assert_eq!(out.usage["external"], true);
    let log = read_record(&record);
    assert!(log.contains("\"role prompt\""), "{log}");
    let out2 = session
        .prompt_task("second task", &CancellationToken::new())
        .await
        .expect("second prompt");
    assert!(out2.report.contains("second task"), "{out2:?}");
    let log = read_record(&record);
    let prompts: Vec<serde_json::Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v.get("method").and_then(serde_json::Value::as_str) == Some("session/prompt"))
        .collect();
    assert_eq!(prompts.len(), 2, "{log}");
    let second_texts: Vec<&str> = prompts[1]["params"]["prompt"]
        .as_array()
        .expect("prompt array")
        .iter()
        .filter_map(|m| m["text"].as_str())
        .collect();
    assert_eq!(second_texts, vec!["second task"], "{log}");
    let transcript_text = std::fs::read_to_string(&path).expect("transcript");
    assert!(
        transcript_text.contains("agent_message_chunk"),
        "{transcript_text}"
    );
    session.kill_child();
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_set_config_option_application() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("lc-config-opt");
    let session = PeerSession::start(
        template(&record, "config_options"),
        &std::env::temp_dir(),
        transcript("lc-config-opt-t"),
    )
    .await
    .expect("start");
    let log = read_record(&record);
    assert!(log.contains("\"session/set_config_option\""), "{log}");
    assert!(!log.contains("\"session/set_model\""), "{log}");
    for config_id in ["model", "effort", "mode"] {
        assert!(log.contains(config_id), "missing {config_id}: {log}");
    }
    session.kill_child();
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_respawn_load_continuation() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("lc-respawn");
    let mut session = PeerSession::start(
        template(&record, "set_model"),
        &std::env::temp_dir(),
        transcript("lc-respawn-t"),
    )
    .await
    .expect("start");
    session.kill_child();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        session.prompt_task("after respawn", &CancellationToken::new()),
    )
    .await
    .expect("respawn prompt timed out")
    .expect("respawn prompt");
    assert!(out.report.contains("after respawn"), "{out:?}");
    let log = read_record(&record);
    assert!(log.contains("\"session/load\""), "{log}");
    session.kill_child();
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_load_refusal_errors() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("lc-load-refuse");
    let mut session = PeerSession::start(
        template(&record, "load_refuse"),
        &std::env::temp_dir(),
        transcript("lc-load-refuse-t"),
    )
    .await
    .expect("start");
    session.kill_child();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let err = session
        .prompt_task("after death", &CancellationToken::new())
        .await
        .expect_err("load refusal must error");
    assert!(err.contains("session/load"), "{err}");
    assert!(err.contains("new"), "{err}");
}
