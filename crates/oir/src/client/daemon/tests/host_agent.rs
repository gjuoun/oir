use std::collections::BTreeMap;

use serde_json::json;

use super::build;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::CliOverrides;

fn fixture(
    name: &str,
) -> (
    TempTree,
    std::sync::Arc<Shared>,
    std::sync::Arc<crate::kernel::config::Config>,
) {
    let tree = TempTree::new("oir-host-agent", name);
    let config = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}},
    })
    .to_string();
    std::fs::write(tree.cfg().join("config.json"), config).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Shared::default();
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    (tree, std::sync::Arc::new(shared), cfg)
}

#[tokio::test]
async fn service_rejects_unknown_jobs_and_bad_requests() {
    let (tree, shared, cfg) = fixture("svc");
    let store = shared.store(&cfg).unwrap();
    let service = build(&cfg, &shared, store, "sid-host")
        .await
        .expect("service");
    assert!(!service.has_running());
    let err = service
        .call("agent_kill", &json!({"job_id": "nope"}))
        .await
        .expect_err("unknown job");
    assert!(err.contains("nope"), "{err}");
    let err = service
        .call("agent_steer", &json!({"job_id": "nope", "task": "x"}))
        .await
        .expect_err("not active");
    assert!(err.contains("nope"), "{err}");
    let err = service
        .call("agent_prompt", &json!({"task": ""}))
        .await
        .expect_err("empty task");
    assert!(!err.is_empty(), "{err}");
    drop(tree);
}
