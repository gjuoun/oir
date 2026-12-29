//! Step 8 real-machine smoke: drive a real agy ACP session through
//! the peer lifecycle (ignored by default; needs a local agy
//! install and model access).

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::transcript_path;
use crate::kernel::peer::PeerSession;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};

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
        workdir: None,
        env: BTreeMap::new(),
        prompt: "You are a smoke-test peer. Reply briefly.".to_owned(),
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs local agy install and model access"]
async fn real_agy_peer_smoke() {
    let transcript = transcript_path("agy-smoke-t");
    let mut session = tokio::time::timeout(
        Duration::from_secs(60),
        PeerSession::start(agy_template(), &std::env::temp_dir(), transcript.clone()),
    )
    .await
    .expect("agy start timed out")
    .expect("agy start");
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
    assert!(
        out.report.contains("PEER-SMOKE-9151"),
        "codeword missing from report: {}",
        out.report
    );
    let transcript_text = std::fs::read_to_string(&transcript).unwrap_or_default();
    assert!(!transcript_text.is_empty(), "transcript must be non-empty");
    assert_eq!(out.usage["external"], true);
    println!(
        "PEER_SMOKE_OK status={} report={:.200}",
        out.status, out.report
    );
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs local agy install and model access"]
async fn real_agy_peer_steer_hands_over_the_turn() {
    let transcript = transcript_path("agy-steer-t");
    let mut session = tokio::time::timeout(
        Duration::from_secs(60),
        PeerSession::start(agy_template(), &std::env::temp_dir(), transcript.clone()),
    )
    .await
    .expect("agy start timed out")
    .expect("agy start");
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
    let out = tokio::time::timeout(Duration::from_secs(180), turn)
        .await
        .expect("agy steer turn timed out")
        .expect("join")
        .expect("prompt");
    conn.kill_child();
    assert_eq!(out.status, "completed", "report: {}", out.report);
    assert!(
        out.report.contains("STEER-SMOKE-4417"),
        "steer text missing from report: {}",
        out.report
    );
    println!("PEER_STEER_SMOKE_OK report={:.200}", out.report);
}
