//! workdir resolution for peer jobs: the peer_prompt call argument
use super::{job_template, prompt, record_path, wait_injected};
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::store::Store;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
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
        let template = job_template(&self.record, &[]);
        PeerCtx {
            cwd: self.parent_cwd.clone(),
            ..super::peer_ctx(self.store.clone(), &self.parent, template, 4)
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
    let base = record_path(&format!("wd-{tag}")).with_extension("d");
    let parent_cwd = base.join("parent");
    let arg_dir = base.join("arg");
    for d in [&parent_cwd, &arg_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let store = Store::open(base.join("db")).expect("store");
    let parent = super::parent_session(&store);
    Fixture {
        base,
        parent_cwd,
        arg_dir,
        store,
        parent,
        record: record_path(&format!("workdir-{tag}")),
    }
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
    let __g0 = schema["properties"]["workdir"]["description"].as_str();
    let desc = __g0.expect("workdir description");
    assert!(desc.contains("inherit this session's cwd"), "{desc}");
    assert_eq!(schema["required"], json!(["task"]));
    let text = crate::kernel::peer::prompt_description(&[]);
    assert!(text.contains("workdir"), "{text}");
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_arg_default_and_resume_ignores() {
    let _gate = super::job_gate("gate");
    let fx = fixture("priority");
    let ctx = fx.ctx();
    // No arg: the new job inherits the parent cwd.
    let ack = prompt(&ctx, json!({"task": "a", "peer": "agy"}))
        .await
        .expect("job a");
    let job_a = super::ack_job(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job a injected");
    wait_until(&fx.record, "first session/new", || {
        !session_new_cwds(&fx.record).is_empty()
    })
    .await;
    let __a = session_new_cwds(&fx.record);
    assert_eq!(__a, vec![fx.parent_cwd.to_string_lossy().into_owned()]);
    let __c1 = fx.store.get_session(&job_a);
    let session = __c1.unwrap().expect("job a session");
    assert_eq!(session.cwd, fx.parent_cwd.to_string_lossy());
    // Call arg sets a new job cwd.
    let ack = prompt(
        &ctx,
        json!({"task": "b", "peer": "agy", "workdir": fx.arg_dir.to_string_lossy()}),
    )
    .await
    .expect("job b");
    let job_b = super::ack_job(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job b injected");
    wait_until(&fx.record, "second session/new", || {
        session_new_cwds(&fx.record).len() >= 2
    })
    .await;
    let __a = &session_new_cwds(&fx.record)[1];
    let __b = &fx.arg_dir.to_string_lossy();
    assert_eq!(__a, __b);
    let __c2 = fx.store.get_session(&job_b);
    let session = __c2.unwrap().expect("job b session");
    assert_eq!(session.cwd, fx.arg_dir.to_string_lossy());
    // Resume ignores workdir entirely (even a nonexistent path) and
    // opens no new harness session.
    let before = prompt_count(&fx.record);
    let ack = prompt(
        &ctx,
        json!({"task": "a2", "job_id": job_a, "workdir":
    "/nonexistent-oir-wd-xyz"}),
    )
    .await
    .expect("resume ignores workdir");
    assert!(ack.contains(&job_a), "{ack}");
    let __a = wait_injected(&fx.store, &fx.parent).await;
    assert!(__a, "resume injected");
    wait_until(&fx.record, "resume prompt", || {
        prompt_count(&fx.record) > before
    })
    .await;
    let __a = session_new_cwds(&fx.record).len();
    assert_eq!(__a, 2, "resume must not open a new harness session");
    let fx = fixture("default");
    let ctx = fx.ctx();
    let before = crate::kernel::peer::job::running_count();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "agy", "workdir": "missing-dir"}),
    )
    .await
    .expect_err("missing workdir must error");
    assert!(err.contains("does not exist"), "{err}");
    assert!(err.contains("missing-dir"), "{err}");
    let __a = crate::kernel::peer::job::running_count();
    assert_eq!(__a, before, "bad workdir must not occupy a slot");
    let file = fx.parent_cwd.join("afile");
    std::fs::write(&file, "x").unwrap();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "agy", "workdir": file
    .to_string_lossy()}),
    )
    .await
    .expect_err("file workdir must error");
    assert!(err.contains("is not a directory"), "{err}");
    let __g0 = prompt(&ctx, json!({"task": "x", "peer": "agy", "workdir": "  "})).await;
    let err = __g0.expect_err("blank workdir must error");
    assert!(err.contains("must not be empty"), "{err}");
    let __c1 = prompt(&ctx, json!({"task": "x", "peer": "agy"})).await;
    let ack = __c1.expect("default cwd job");
    let __a = wait_injected(&fx.store, &fx.parent).await;
    assert!(__a, "default job injected");
    let job_id = super::ack_job(&ack);
    let session = fx.store.get_session(&job_id).unwrap().expect("session");
    assert_eq!(session.cwd, fx.parent_cwd.to_string_lossy());
}
