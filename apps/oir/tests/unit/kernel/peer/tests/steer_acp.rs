//! ACP steer: a second session/prompt on the same session is the steer.
use super::{fixture_command, record_path};
use crate::kernel::peer::AcpConn;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
fn env(record: &Path, mode: &str, delay_ms: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "FAKE_ACP_RECORD".to_owned(),
            record.to_string_lossy().into_owned(),
        ),
        ("FAKE_ACP_MODE".to_owned(), mode.to_owned()),
        ("FAKE_ACP_DELAY_MS".to_owned(), delay_ms.to_owned()),
    ])
}
async fn start(record: &Path, mode: &str, delay_ms: &str) -> (AcpConn, String) {
    let __a0 = &fixture_command();
    let __a1 = &env(record, mode, delay_ms);
    let conn = AcpConn::spawn(__a0, __a1, &std::env::temp_dir(), None).expect("spawn fixture");
    conn.initialize().await.expect("initialize");
    let (sid, _) = conn
        .new_session(&std::env::temp_dir(), &[])
        .await
        .expect("session/new");
    (conn, sid)
}
/// Wait until the harness recorded its first prompt frame.
async fn wait_prompt(record: &Path) {
    for _ in 0..200 {
        let log = std::fs::read_to_string(record).unwrap_or_default();
        if log.contains("\"prompt_texts\"") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("fixture never recorded a prompt");
}
fn prompt_texts(record: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|frame| {
            let texts = frame.get("prompt_texts")?.as_array()?;
            Some(
                texts
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect(),
            )
        })
        .collect()
}
fn joined_text(updates: &[Value]) -> String {
    updates
        .iter()
        .filter_map(|u| u["params"]["update"]["content"]["text"].as_str())
        .collect()
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn acp_steer_false_without_active_round() {
    let _gate = super::job_gate("gate");
    let record = record_path("steer-idle");
    let (conn, _sid) = start(&record, "steer", "0").await;
    let __a = !conn.steer("too early".to_owned());
    assert!(__a, "no round is active yet");
    conn.kill_child();
    let record = record_path("steer-native");
    let (conn, sid) = start(&record, "steer", "300").await;
    let mut updates = Vec::new();
    let mut on_update = |update: Value| updates.push(update);
    let round = async {
        conn.prompt_stream(&sid, &["first".to_owned()], &mut on_update)
            .await
    };
    let steer = async {
        wait_prompt(&record).await;
        let __a = conn.steer("steered".to_owned());
        assert!(__a, "the active round takes the steer");
    };
    let (result, ()) = tokio::join!(round, steer);
    let result = result.expect("round");
    assert_eq!(result["stopReason"], "end_turn");
    assert_eq!(joined_text(&updates), "steered", "updates: {updates:?}");
    let __a = prompt_texts(&record);
    let __b = vec![vec!["first".to_owned()], vec!["steered".to_owned()]];
    assert_eq!(__a, __b);
    conn.kill_child();
    let record = record_path("steer-busy");
    let (conn, sid) = start(&record, "busy", "200").await;
    let mut updates = Vec::new();
    let mut on_update = |update: Value| updates.push(update);
    let round = async {
        conn.prompt_stream(&sid, &["first".to_owned()], &mut on_update)
            .await
    };
    let steer = async {
        wait_prompt(&record).await;
        assert!(conn.steer("steered".to_owned()));
    };
    let (result, ()) = tokio::join!(round, steer);
    let result = result.expect("round");
    assert_eq!(result["stopReason"], "end_turn");
    let text = joined_text(&updates);
    assert!(text.contains("first"), "updates: {updates:?}");
    assert!(text.contains("steered"), "updates: {updates:?}");
    // The refused steer frame is rejected before any prompt is recorded;
    // the retry is the second prompt the harness actually ran.
    let __a = prompt_texts(&record);
    let __b = vec![vec!["first".to_owned()], vec!["steered".to_owned()]];
    assert_eq!(__a, __b);
    let log = std::fs::read_to_string(&record).unwrap_or_default();
    assert_eq!(log.matches("rejected_prompt").count(), 1, "{log}");
    conn.kill_child();
}
