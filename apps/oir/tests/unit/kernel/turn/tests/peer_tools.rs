use super::*;
use crate::kernel::peer::{PeerKind, PeerTemplate};
use crate::kernel::store::SessionOptions;
use std::collections::BTreeMap;
macro_rules! peer_call {
    ($ctx:expr, $name:expr, $args:expr) => {
        peer::call_tool($ctx, $name, &$args).await
    };
}
fn peer_tpl(record: &std::path::Path, delay_ms: &str) -> PeerTemplate {
    let __t0 = record.to_string_lossy().into_owned();
    let env: BTreeMap<String, String> = BTreeMap::from([
        ("FAKE_ACP_RECORD".to_owned(), __t0),
        ("FAKE_ACP_DELAY_MS".to_owned(), delay_ms.to_owned()),
    ]);
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: vec![
            "bun".to_owned(),
            "run".to_owned(),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/unit/kernel/peer/tests/fake_acp.mjs"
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
        assert!(with_peers.system.contains(line));
    }
    let without = TurnSetup::root(Limits::default(), Subagents::On, None, None, &cwd);
    assert!(!without.system.contains("  peer_prompt —"));
    assert!(!without.system.contains("  peer_steer —"));
    assert!(!without.system.contains("  peer_kill —"));
}
async fn wait_peer_reports(store: &Store, parent: &str, count: usize) -> Vec<Value> {
    for _ in 0..200 {
        let _ = peer::inject_completed_peer(store, parent);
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
fn peer_store(tag: &str) -> (Store, String) {
    let mut store = Store::open(tmp_path(tag)).expect("store");
    let __c1 = store.create_session("/tmp", SessionOptions::default());
    let parent = __c1.expect("parent session");
    (store, parent)
}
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
    let _gate = peer::job_gate("gate");
    let (store, parent) = peer_store("flow-db");
    let cwd = std::env::temp_dir();
    let record = tmp_path("flow");
    let setup = peer_setup(&cwd, peer_tpl_mode(&record, "1500", "steer"));
    let ctx = super::super::peer_host::peer_ctx(&store, &parent, &cwd, &setup);
    let ack = peer_call!(
        &ctx,
        "peer_prompt",
        json!({"task": "first task", "peer": "agy"})
    )
    .expect("prompt ack");
    let job_id = serde_json::from_str::<Value>(&ack).expect("ack")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let err = peer_call!(
        &ctx,
        "peer_prompt",
        json!({"task": "again", "job_id": job_id})
    )
    .expect_err("running prompt must error");
    has(&err, "peer_steer");
    wait_prompts(&record, 1).await;
    let steer_ack = peer_call!(
        &ctx,
        "peer_steer",
        json!({"task": "steered task", "job_id":
    job_id})
    )
    .expect("steer ack");
    lacks(&steer_ack, "fallback");
    let reports = wait_peer_reports(&store, &parent, 1).await;
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["outcome"], "ok");
    has(
        reports[0]["text"].as_str().expect("steer report"),
        "steered task",
    );
    let ack = peer_call!(
        &ctx,
        "peer_prompt",
        json!({"task": "long task", "job_id": job_id})
    )
    .expect("continue ack");
    has(&ack, "running");
    wait_prompts(&record, 3).await;
    let kill_out = super::super::peer_host::dispatch_peer(
        &store,
        &parent,
        &cwd,
        &setup,
        "peer_kill",
        &json!({"job_id": job_id}),
    )
    .await;
    assert!(!kill_out.is_error);
    has(&kill_out.content, "cancelled");
    let reports = wait_peer_reports(&store, &parent, 2).await;
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[1]["outcome"], "killed");
    let err = peer_call!(
        &ctx,
        "peer_steer",
        json!({"task": "too late", "job_id": job_id})
    )
    .expect_err("idle steer must error");
    has(&err, "peer_prompt");
    let ack = peer_call!(
        &ctx,
        "peer_prompt",
        json!({"task": "continue task", "job_id": job_id})
    )
    .expect("continue ack");
    has(&ack, "running");
    let reports = wait_peer_reports(&store, &parent, 3).await;
    assert_eq!(reports.len(), 3);
    let __a0 = "continue task";
    has(reports[2]["text"].as_str().expect("continue report"), __a0);
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_completion_arrives_for_injection() {
    let _gate = peer::job_gate("gate");
    let (store, parent) = peer_store("wait-db");
    let cwd = std::env::temp_dir();
    let setup = peer_setup(&cwd, peer_tpl(&tmp_path("wait"), "400"));
    let ctx = super::super::peer_host::peer_ctx(&store, &parent, &cwd, &setup);
    let ack = peer_call!(
        &ctx,
        "peer_prompt",
        json!({"task": "wait task", "peer": "agy"})
    )
    .expect("prompt ack");
    has(&ack, "running");
    assert!(!peer::has_completed_for(&parent));
    let mut ready = false;
    for _ in 0..200 {
        if peer::peer_wait_state(&parent) == peer::PeerWait::Ready {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ready);
    assert!(peer::inject_completed_peer(&store, &parent).unwrap_or(false));
    let events = store.head_path(&parent).expect("parent events");
    assert!(
        events
            .iter()
            .any(|e| e.kind == "context" && e.payload.contains("<peer-result"))
    );
}
