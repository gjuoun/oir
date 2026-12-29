//! workdir resolution for peer jobs: the peer_prompt call argument
//! wins, otherwise the parent cwd; bad paths error before a slot is
//! reserved; resume ignores workdir. Driven by the fake ACP harness,
//! which records the cwd of every session/new frame.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::job_tests::{job_template, wait_injected};
use super::record_path;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::store::{SessionOptions, Store};

struct Fixture {
    base: PathBuf,
    parent_cwd: PathBuf,
    arg_dir: PathBuf,
    store: Store,
    parent: String,
    record: PathBuf,
}

impl Fixture {
    fn ctx(&self) -> PeerCtx {
        PeerCtx {
            store: self.store.clone(),
            parent_sid: self.parent.clone(),
            cwd: self.parent_cwd.clone(),
            templates: Arc::new(vec![job_template(&self.record, &[])]),
            errors: Arc::new(Vec::new()),
            max_parallel: 4,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
        let _ = std::fs::remove_file(&self.record);
    }
}

fn fixture(tag: &str) -> Fixture {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let base =
        std::env::temp_dir().join(format!("oir-peer-wd-{tag}-{}-{nanos}", std::process::id()));
    let parent_cwd = base.join("parent");
    let arg_dir = base.join("arg");
    for d in [&parent_cwd, &arg_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let store = Store::open(base.join("db")).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    Fixture {
        base,
        parent_cwd,
        arg_dir,
        store,
        parent,
        record: record_path(&format!("workdir-{tag}")),
    }
}

fn job_id_of(ack: &str) -> String {
    serde_json::from_str::<Value>(ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned()
}

async fn prompt(ctx: &PeerCtx, input: Value) -> Result<String, String> {
    crate::kernel::peer::call_tool(ctx, "peer_prompt", &input).await
}

fn frames(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn session_new_cwds(record: &Path) -> Vec<String> {
    frames(record)
        .iter()
        .filter(|v| v.get("method").and_then(Value::as_str) == Some("session/new"))
        .filter_map(|v| v["params"]["cwd"].as_str().map(ToOwned::to_owned))
        .collect()
}

fn prompt_count(record: &Path) -> usize {
    frames(record)
        .iter()
        .filter(|v| v.get("prompt_texts").is_some())
        .count()
}

async fn wait_until(record: &Path, what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "timed out waiting for {what}; record: {:?}",
        std::fs::read_to_string(record).unwrap_or_default()
    );
}

#[test]
fn peer_prompt_schema_and_description_advertise_workdir() {
    let schema = crate::kernel::peer::prompt_schema(&[]);
    assert_eq!(schema["properties"]["workdir"]["type"], json!("string"));
    let desc = schema["properties"]["workdir"]["description"]
        .as_str()
        .expect("workdir description");
    assert!(desc.contains("inherit this session's cwd"), "{desc}");
    assert_eq!(schema["required"], json!(["task"]));
    let text = crate::kernel::peer::prompt_description(&[]);
    assert!(text.contains("workdir"), "{text}");
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_arg_default_and_resume_ignores() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let fx = fixture("priority");
    let ctx = fx.ctx();
    // No arg: the new job inherits the parent cwd.
    let ack = prompt(&ctx, json!({"task": "a", "peer": "agy"}))
        .await
        .expect("job a");
    let job_a = job_id_of(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job a injected");
    wait_until(&fx.record, "first session/new", || {
        !session_new_cwds(&fx.record).is_empty()
    })
    .await;
    assert_eq!(
        session_new_cwds(&fx.record),
        vec![fx.parent_cwd.to_string_lossy().into_owned()]
    );
    let session = fx
        .store
        .get_session(&job_a)
        .unwrap()
        .expect("job a session");
    assert_eq!(session.cwd, fx.parent_cwd.to_string_lossy());
    // Call arg sets a new job cwd.
    let ack = prompt(
        &ctx,
        json!({"task": "b", "peer": "agy", "workdir": fx.arg_dir.to_string_lossy()}),
    )
    .await
    .expect("job b");
    let job_b = job_id_of(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job b injected");
    wait_until(&fx.record, "second session/new", || {
        session_new_cwds(&fx.record).len() >= 2
    })
    .await;
    assert_eq!(
        session_new_cwds(&fx.record)[1],
        fx.arg_dir.to_string_lossy()
    );
    let session = fx
        .store
        .get_session(&job_b)
        .unwrap()
        .expect("job b session");
    assert_eq!(session.cwd, fx.arg_dir.to_string_lossy());
    // Resume ignores workdir entirely (even a nonexistent path) and
    // opens no new harness session.
    let before = prompt_count(&fx.record);
    let ack = prompt(
        &ctx,
        json!({"task": "a2", "job_id": job_a, "workdir": "/nonexistent-oir-wd-xyz"}),
    )
    .await
    .expect("resume ignores workdir");
    assert!(ack.contains(&job_a), "{ack}");
    assert!(
        wait_injected(&fx.store, &fx.parent).await,
        "resume injected"
    );
    wait_until(&fx.record, "resume prompt", || {
        prompt_count(&fx.record) > before
    })
    .await;
    assert_eq!(
        session_new_cwds(&fx.record).len(),
        2,
        "resume must not open a new harness session"
    );
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_default_parent_and_bad_path_takes_no_slot() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let fx = fixture("default");
    let ctx = fx.ctx();
    let before = crate::kernel::peer::job_ops::running_count();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "agy", "workdir": "missing-dir"}),
    )
    .await
    .expect_err("missing workdir must error");
    assert!(err.contains("does not exist"), "{err}");
    assert!(err.contains("missing-dir"), "{err}");
    assert_eq!(
        crate::kernel::peer::job_ops::running_count(),
        before,
        "bad workdir must not occupy a slot"
    );
    let file = fx.parent_cwd.join("afile");
    std::fs::write(&file, "x").unwrap();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "agy", "workdir": file.to_string_lossy()}),
    )
    .await
    .expect_err("file workdir must error");
    assert!(err.contains("is not a directory"), "{err}");
    let err = prompt(&ctx, json!({"task": "x", "peer": "agy", "workdir": "  "}))
        .await
        .expect_err("blank workdir must error");
    assert!(err.contains("must not be empty"), "{err}");
    let ack = prompt(&ctx, json!({"task": "x", "peer": "agy"}))
        .await
        .expect("default cwd job");
    assert!(
        wait_injected(&fx.store, &fx.parent).await,
        "default job injected"
    );
    let job_id = job_id_of(&ack);
    let session = fx.store.get_session(&job_id).unwrap().expect("session");
    assert_eq!(session.cwd, fx.parent_cwd.to_string_lossy());
}
