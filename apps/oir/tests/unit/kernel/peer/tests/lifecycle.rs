//! Step 3 lifecycle tests against the fake ACP fixture variants.
use super::{
    peer_template, read_record, record_path, start_peer, start_peer_path, transcript_path,
};
use serde_json::Value;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
fn template(record: &std::path::Path, mode: &str) -> crate::kernel::peer::template::PeerTemplate {
    peer_template(
        record,
        Some(mode),
        Some("gemini-helium-low"),
        Some("high"),
        Some("build"),
        &[],
    )
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_set_model_and_first_prompt_shape() {
    let _gate = super::job_gate("gate");
    let record = record_path("lc-set-model");
    let path = transcript_path("lc-set-model-t");
    let __g0 = start_peer_path(template(&record, "set_model"), path.clone()).await;
    let mut session = __g0.expect("start");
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
    let __c1 = prompts[1]["params"]["prompt"].as_array();
    let __g0 = __c1.expect("prompt array");
    let second_texts: Vec<&str> = __g0.iter().filter_map(|m| m["text"].as_str()).collect();
    assert_eq!(second_texts, vec!["second task"], "{log}");
    let transcript_text = std::fs::read_to_string(&path).expect("transcript");
    let __a = transcript_text.contains("agent_message_chunk");
    assert!(__a, "{transcript_text}");
    session.kill_child();
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_set_config_option_application() {
    let _gate = super::job_gate("gate");
    let record = record_path("lc-config-opt");
    let __g0 = start_peer(template(&record, "config_options"), "lc-config-opt-t").await;
    let session = __g0.expect("start");
    let log = read_record(&record);
    assert!(log.contains("\"session/set_config_option\""), "{log}");
    assert!(!log.contains("\"session/set_model\""), "{log}");
    for config_id in ["model", "effort", "mode"] {
        assert!(log.contains(config_id), "missing {config_id}: {log}");
    }
    session.kill_child();
    let record = record_path("lc-config-id");
    let path = transcript_path("lc-config-id-t");
    let __g0 = start_peer_path(template(&record, "config_options_id"), path.clone()).await;
    let session = __g0.expect("start");
    let log = read_record(&record);
    assert!(!log.contains("\"session/set_model\""), "{log}");
    let applied: Vec<serde_json::Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| {
            v.get("method").and_then(serde_json::Value::as_str) == Some("session/set_config_option")
        })
        .map(|v| v["params"].clone())
        .collect();
    let __g0 = applied.iter();
    let __g1 = __g0.filter_map(|p| p.get("configId").and_then(serde_json::Value::as_str));
    let config_ids: Vec<&str> = __g1.collect();
    assert_eq!(config_ids, vec!["model", "effortLevel", "mode"], "{log}");
    let stderr_path = path.with_file_name(
        path.file_name()
            .expect("transcript name")
            .to_string_lossy()
            .replace(".transcript.jsonl", "-stderr.log"),
    );
    let mut stderr_text = String::new();
    for _ in 0..50 {
        stderr_text = std::fs::read_to_string(&stderr_path).unwrap_or_default();
        if stderr_text.contains("fake-acp stderr ready") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let __a = stderr_text.contains("fake-acp stderr ready");
    assert!(__a, "stderr log {stderr_path:?}: {stderr_text}");
    session.kill_child();
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_respawn_load_continuation() {
    let _gate = super::job_gate("gate");
    let record = record_path("lc-respawn");
    let __g0 = start_peer(template(&record, "set_model"), "lc-respawn-t").await;
    let mut session = __g0.expect("start");
    session.kill_child();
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
    let record = record_path("lc-load-refuse");
    let __g0 = start_peer(template(&record, "load_refuse"), "lc-load-refuse-t").await;
    let mut session = __g0.expect("start");
    session.kill_child();
    let err = session
        .prompt_task("after death", &CancellationToken::new())
        .await
        .expect_err("load refusal must error");
    assert!(err.contains("session/load"), "{err}");
    assert!(err.contains("new"), "{err}");
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_lifecycle_error_details_surfaced() {
    let _gate = super::job_gate("gate");
    let record = record_path("lc-error-details");
    let err = match start_peer(template(&record, "error_details"), "lc-error-details-t").await {
        Ok(session) => {
            session.kill_child();
            panic!("set_model refusal must fail the start");
        }
        Err(e) => e,
    };
    assert!(err.contains("Internal error"), "{err}");
    assert!(err.contains("no persistence classification"), "{err}");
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
async fn applied(mode: &str, tag: &str) -> Vec<String> {
    let record = record_path(tag);
    let __a0 = Some("claude-haiku-5.5");
    let tpl = peer_template(&record, Some(mode), __a0, Some("low"), Some("build"), &[]);
    let session = start_peer_path(tpl, transcript_path(&format!("{tag}-t")))
        .await
        .expect("start");
    let ids = applied_config_ids(&record);
    session.kill_child();
    ids
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn apply_settings_uses_config_options_from_set_config_option_response() {
    let _gate = super::job_gate("gate");
    let __a = &applied("config_dynamic", "cfg-dynamic").await;
    let __b = &vec!["model", "effortLevel", "mode"];
    assert_eq!(__a, __b);
    let __a = &applied("config_null_id", "cfg-null-id").await;
    let __b = &vec!["model", "effortLevel", "mode"];
    assert_eq!(__a, __b);
}
