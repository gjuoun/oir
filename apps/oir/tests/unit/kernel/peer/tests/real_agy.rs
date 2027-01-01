//! Step 8 real-machine smoke: drive a real agy ACP session through
use super::{start_peer_path, transcript_path};
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
fn agy_template() -> PeerTemplate {
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: vec![
            "agy".to_owned(),
            "acp".to_owned(),
            "--dangerously-skip-permissions".to_owned(),
        ],
        model: Some("gemini-helium-low".to_owned()),
        effort: None,
        mode: None,
        description: "agy helium low smoke".to_owned(),
        env: BTreeMap::new(),
        prompt: "You are a smoke-test peer. Reply briefly.".to_owned(),
    }
}
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs local agy install and model access"]
async fn real_agy_peer_smoke() {
    let transcript = transcript_path("agy-smoke-t");
    let __a0 = Duration::from_secs(60);
    let __t = tokio::time::timeout(__a0, start_peer_path(agy_template(), transcript.clone()));
    let mut session = __t.await.expect("agy start timed out").expect("agy start");
    let out = tokio::time::timeout(
        Duration::from_secs(180),
        session.prompt_task(
            "Reply with exactly the codeword PEER-SMOKE-9151 and nothing else.",
            &CancellationToken::new(),
        ),
    )
    .await
    .expect("agy prompt timed out")
    .expect("agy prompt");
    session.kill_child();
    assert_eq!(out.status, "completed", "report: {}", out.report);
    let __a = out.report.contains("PEER-SMOKE-9151");
    assert!(__a, "codeword missing from report: {}", out.report);
    let transcript_text = std::fs::read_to_string(&transcript).unwrap_or_default();
    assert!(!transcript_text.is_empty(), "transcript must be non-empty");
    assert_eq!(out.usage["external"], true);
    let __a0 = out.status;
    println!("PEER_SMOKE_OK status={} report={:.200}", __a0, out.report);
    let transcript = transcript_path("agy-steer-t");
    let __a0 = Duration::from_secs(60);
    let __t = tokio::time::timeout(__a0, start_peer_path(agy_template(), transcript.clone()));
    let mut session = __t.await.expect("agy start timed out").expect("agy start");
    let conn = session.conn();
    let turn = tokio::spawn(async move {
        session
            .prompt_task_stream(
                "Count slowly from 1 to 80, one number per line, then say DONE-COUNT.",
                &CancellationToken::new(),
                &mut |_update: &Value| {},
            )
            .await
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        conn.steer(
            "STOP counting and reply with exactly STEER-SMOKE-4417 and nothing else.".to_owned()
        ),
        "the running round must accept the steer"
    );
    let __c1 = tokio::time::timeout(Duration::from_secs(180), turn);
    let __c2 = __c1.await.expect("agy steer turn timed out");
    let out = __c2.expect("join").expect("prompt");
    conn.kill_child();
    assert_eq!(out.status, "completed", "report: {}", out.report);
    let __a = out.report.contains("STEER-SMOKE-4417");
    assert!(__a, "steer text missing from report: {}", out.report);
    println!("PEER_STEER_SMOKE_OK report={:.200}", out.report);
}
