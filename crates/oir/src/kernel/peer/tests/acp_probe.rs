//! Step 1 probe: initialize -> session/new -> prompt (with permission
//! auto-allow) -> cancel against the fake ACP fixture.

use std::time::Duration;

use super::{env_with, fixture_command, record_path};
use crate::kernel::peer::AcpConn;

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_acp_probe_handshake() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("probe");
    let conn = AcpConn::spawn(
        &fixture_command(),
        &env_with("FAKE_ACP_RECORD", &record),
        &std::env::temp_dir(),
        None,
    )
    .expect("spawn fixture");
    let init = tokio::time::timeout(Duration::from_secs(10), conn.initialize())
        .await
        .expect("initialize timed out")
        .expect("initialize");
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
    let joined: String = updates
        .iter()
        .filter_map(|u| u["params"]["update"]["content"]["text"].as_str())
        .collect();
    assert!(
        joined.contains("FAKE-REPORT:do task"),
        "updates: {updates:?}"
    );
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
