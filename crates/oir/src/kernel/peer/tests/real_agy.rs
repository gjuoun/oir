//! Step 8 real-machine smoke: drive a real agy ACP session through
//! the peer lifecycle (ignored by default; needs a local agy
//! install and model access).

use std::collections::BTreeMap;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::record_path;
use crate::kernel::peer::PeerSession;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs local agy install and model access"]
async fn real_agy_peer_smoke() {
    let template = PeerTemplate {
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
    };
    let transcript = record_path("agy-smoke-t").with_extension("transcript.jsonl");
    let mut session = tokio::time::timeout(
        Duration::from_secs(60),
        PeerSession::start(template, &std::env::temp_dir(), transcript.clone()),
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
