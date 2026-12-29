//! Step 5 peer tool surface tests: codemode declaration gating on
//! peer templates, and prompt/steer/kill validation + fallback flow
//! through the turn peer host seams.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::kernel::peer::{PeerKind, PeerTemplate};
use crate::kernel::store::SessionOptions;

fn peer_tpl(record: &std::path::Path, delay_ms: &str) -> PeerTemplate {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert(
        "FAKE_ACP_RECORD".to_owned(),
        record.to_string_lossy().into_owned(),
    );
    env.insert("FAKE_ACP_DELAY_MS".to_owned(), delay_ms.to_owned());
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: vec![
            "bun".to_owned(),
            "run".to_owned(),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/kernel/peer/tests/fake_acp.mjs"
            )
            .to_owned(),
        ],
        model: Some("gemini-helium-low".to_owned()),
        effort: None,
        mode: None,
        description: "fake agy peer".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}

fn tmp_path(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "oir-turn-peer-{tag}-{}-{nanos}",
        std::process::id()
    ))
}

fn peer_setup(cwd: &std::path::Path, tpl: PeerTemplate) -> TurnSetup {
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, cwd);
    setup.set_peers(Arc::new(vec![tpl]), Arc::new(Vec::new()), 4, true);
    setup
}

#[test]
fn peer_tools_declaration_gated_on_templates() {
    let cwd = std::env::temp_dir();
    let with_peers = peer_setup(&cwd, peer_tpl(&tmp_path("decl"), "0"));
    for line in [
        "  peer_prompt — Delegate a self-contained task to a peer job.",
        "  peer_steer — Steer a running peer job.",
        "  peer_kill — Cancel a running peer job's current turn.",
    ] {
        assert!(
            with_peers.system.contains(line),
            "peer tool line {line:?} missing when templates exist: {}",
            with_peers.system
        );
    }
    let without = TurnSetup::root(Limits::default(), Subagents::On, None, None, &cwd);
    assert!(!without.system.contains("  peer_prompt —"));
    assert!(!without.system.contains("  peer_steer —"));
    assert!(!without.system.contains("  peer_kill —"));
}

async fn wait_peer_reports(store: &Store, parent: &str, count: usize) -> Vec<Value> {
    for _ in 0..200 {
        let _ = crate::kernel::peer::inject_completed_peer(store, parent);
        let events = store.head_path(parent).expect("parent events");
        let reports: Vec<Value> = events
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<peer-result"))
            .filter_map(|e| serde_json::from_str(&e.payload).ok())
            .collect();
        if reports.len() >= count {
            return reports;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Vec::new()
}

fn peer_tpl_mode(record: &std::path::Path, delay_ms: &str, mode: &str) -> PeerTemplate {
    let mut tpl = peer_tpl(record, delay_ms);
    tpl.env.insert("FAKE_ACP_MODE".to_owned(), mode.to_owned());
    tpl
}

/// Wait until the harness record has at least `count` prompt frames.
async fn wait_prompts(record: &std::path::Path, count: usize) {
    for _ in 0..200 {
        let log = std::fs::read_to_string(record).unwrap_or_default();
        if log.matches("\"prompt_texts\"").count() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_tools_steer_and_kill_flow() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let db = tmp_path("flow-db");
    let mut store = Store::open(&db).expect("store");
    let parent = store
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let cwd = std::env::temp_dir();
    let record = tmp_path("flow");
    let setup = peer_setup(&cwd, peer_tpl_mode(&record, "1500", "steer"));
    let ctx = super::super::peer_host::peer_ctx(&store, &parent, &cwd, &setup);
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "first task", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
    let job_id = serde_json::from_str::<Value>(&ack).expect("ack")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    // Running job: prompt again errors toward steer.
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "again", "job_id": job_id }),
    )
    .await
    .expect_err("running prompt must error");
    assert!(err.contains("peer_steer"), "{err}");
    // ACP steer is a second session/prompt: the ack has no fallback and
    // the steer text owns the rest of the turn.
    wait_prompts(&record, 1).await;
    let steer_ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "task": "steered task", "job_id": job_id }),
    )
    .await
    .expect("steer ack");
    assert!(!steer_ack.contains("fallback"), "{steer_ack}");
    let reports = wait_peer_reports(&store, &parent, 1).await;
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0]["outcome"], "ok");
    assert!(
        reports[0]["text"]
            .as_str()
            .expect("steer report")
            .contains("steered task"),
        "{reports:?}"
    );
    // Kill cancels the running turn (session kept).
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "long task", "job_id": job_id }),
    )
    .await
    .expect("continue ack");
    assert!(ack.contains("running"), "{ack}");
    wait_prompts(&record, 3).await;
    let kill_out = super::super::peer_host::dispatch_peer(
        &store,
        &parent,
        &cwd,
        &setup,
        "peer_kill",
        &json!({ "job_id": job_id }),
    )
    .await;
    assert!(!kill_out.is_error, "{}", kill_out.content);
    assert!(
        kill_out.content.contains("cancelled"),
        "{}",
        kill_out.content
    );
    let reports = wait_peer_reports(&store, &parent, 2).await;
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!(reports[1]["outcome"], "killed");
    // Idle now: steer errors toward peer_prompt; prompt continues.
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "task": "too late", "job_id": job_id }),
    )
    .await
    .expect_err("idle steer must error");
    assert!(err.contains("peer_prompt"), "{err}");
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "continue task", "job_id": job_id }),
    )
    .await
    .expect("continue ack");
    assert!(ack.contains("running"), "{ack}");
    let reports = wait_peer_reports(&store, &parent, 3).await;
    assert_eq!(reports.len(), 3, "{reports:?}");
    assert!(
        reports[2]["text"]
            .as_str()
            .expect("continue report")
            .contains("continue task"),
        "{reports:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_completion_arrives_for_injection() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let db = tmp_path("wait-db");
    let mut store = Store::open(&db).expect("store");
    let parent = store
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let cwd = std::env::temp_dir();
    let setup = peer_setup(&cwd, peer_tpl(&tmp_path("wait"), "400"));
    let ctx = super::super::peer_host::peer_ctx(&store, &parent, &cwd, &setup);
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "wait task", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
    assert!(ack.contains("running"), "{ack}");
    assert!(!crate::kernel::peer::has_completed_for(&parent));
    // OIR-179: turn loop no longer waits; poll peer wait-state like a runner.
    let mut ready = false;
    for _ in 0..200 {
        if crate::kernel::peer::peer_wait_state(&parent) == crate::kernel::peer::PeerWait::Ready {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ready, "peer completion becomes ready to inject");
    assert!(crate::kernel::peer::inject_completed_peer(&store, &parent).unwrap_or(false));
    let events = store.head_path(&parent).expect("parent events");
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains("<peer-result")),
        "peer-result injected after completion"
    );
}
