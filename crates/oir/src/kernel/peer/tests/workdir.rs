//! `workdir` resolution for peer jobs: the call argument wins, then
//! the template frontmatter, then the parent cwd; bad paths error
//! before a slot is reserved; resume ignores `workdir`. Driven by a
//! capturing fake OirHost plus the fake ACP harness (`acp` kind).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job_tests::{job_template, wait_injected};
use super::record_path;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::oir::{OirHost, OirTurnFuture, OirTurnOutcome, OirTurnRequest};
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use crate::kernel::store::{SessionOptions, Store};

struct CaptureHost {
    cwds: Mutex<Vec<PathBuf>>,
}

impl OirHost for CaptureHost {
    fn run_turn(&self, request: OirTurnRequest, _cancel: CancellationToken) -> OirTurnFuture {
        self.cwds.lock().unwrap().push(request.cwd.clone());
        Box::pin(async move {
            Ok(OirTurnOutcome {
                session_id: request.session_id.clone(),
                status: "completed".to_owned(),
                stop_reason: "stop".to_owned(),
                report: "done".to_owned(),
                usage: json!({"input_tokens": 1, "output_tokens": 1, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true}),
                transcript: vec![json!({"type": "result", "status": "completed"}).to_string()],
            })
        })
    }

    fn steer(&self, _session_id: &str, _text: &str) -> Result<bool, String> {
        Ok(true)
    }
}

fn oir_template(workdir: Option<String>) -> PeerTemplate {
    PeerTemplate {
        name: "deep".to_owned(),
        kind: PeerKind::Oir,
        command: Vec::new(),
        model: None,
        effort: None,
        mode: None,
        description: "deep".to_owned(),
        workdir,
        env: BTreeMap::new(),
        prompt: "role".to_owned(),
    }
}

struct Fixture {
    base: PathBuf,
    parent_cwd: PathBuf,
    tpl_dir: PathBuf,
    arg_dir: PathBuf,
    store: Store,
    parent: String,
    host: Arc<CaptureHost>,
}

impl Fixture {
    fn ctx(&self, template: PeerTemplate) -> PeerCtx {
        PeerCtx {
            store: self.store.clone(),
            parent_sid: self.parent.clone(),
            cwd: self.parent_cwd.clone(),
            templates: Arc::new(vec![template]),
            errors: Arc::new(Vec::new()),
            max_parallel: 4,
            oir_host: Some(self.host.clone()),
        }
    }

    fn cwds(&self) -> Vec<PathBuf> {
        self.host.cwds.lock().unwrap().clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn fixture(tag: &str, template_workdir: Option<String>) -> (Fixture, PeerCtx) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let base =
        std::env::temp_dir().join(format!("oir-peer-wd-{tag}-{}-{nanos}", std::process::id()));
    let parent_cwd = base.join("parent");
    let tpl_dir = base.join("tpl");
    let arg_dir = base.join("arg");
    for d in [&parent_cwd, &tpl_dir, &arg_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let db = base.join("db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let host = Arc::new(CaptureHost {
        cwds: Mutex::new(Vec::new()),
    });
    let fx = Fixture {
        base,
        parent_cwd,
        tpl_dir,
        arg_dir,
        store: store.clone(),
        parent,
        host,
    };
    let ctx = fx.ctx(oir_template(template_workdir));
    (fx, ctx)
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

#[test]
fn peer_prompt_schema_and_description_advertise_workdir() {
    let schema = crate::kernel::peer::prompt_schema(&[]);
    assert_eq!(schema["properties"]["workdir"]["type"], json!("string"));
    let desc = schema["properties"]["workdir"]["description"]
        .as_str()
        .expect("workdir description");
    assert!(desc.contains("overrides the template"), "{desc}");
    assert_eq!(schema["required"], json!(["task"]));
    let text = crate::kernel::peer::prompt_description(&[]);
    assert!(text.contains("workdir"), "{text}");
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_template_then_arg_priority_and_resume_ignores() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (fx, _unused) = fixture("priority", None);
    let ctx = fx.ctx(oir_template(Some(
        fx.tpl_dir.to_string_lossy().into_owned(),
    )));
    // Template workdir applies when no arg is passed.
    let ack = prompt(&ctx, json!({"task": "a", "peer": "deep"}))
        .await
        .expect("job a");
    let job_a = job_id_of(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job a injected");
    assert_eq!(fx.cwds(), vec![fx.tpl_dir.clone()]);
    let session = fx
        .store
        .get_session(&job_a)
        .unwrap()
        .expect("job a session");
    assert_eq!(session.cwd, fx.tpl_dir.to_string_lossy());
    // Call arg beats the template workdir.
    let ack = prompt(
        &ctx,
        json!({"task": "b", "peer": "deep", "workdir": fx.arg_dir.to_string_lossy()}),
    )
    .await
    .expect("job b");
    let job_b = job_id_of(&ack);
    assert!(wait_injected(&fx.store, &fx.parent).await, "job b injected");
    assert_eq!(fx.cwds()[1], fx.arg_dir);
    let session = fx
        .store
        .get_session(&job_b)
        .unwrap()
        .expect("job b session");
    assert_eq!(session.cwd, fx.arg_dir.to_string_lossy());
    // Resume ignores workdir entirely (even a nonexistent path).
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
    assert_eq!(fx.cwds()[2], fx.tpl_dir, "resumed session keeps its cwd");
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_default_parent_and_bad_path_takes_no_slot() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (fx, ctx) = fixture("default", None);
    // Nonexistent workdir: clear error, no slot consumed.
    let before = crate::kernel::peer::job_ops::running_count();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "deep", "workdir": "missing-dir"}),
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
    // A regular file is not a directory.
    let file = fx.parent_cwd.join("afile");
    std::fs::write(&file, "x").unwrap();
    let err = prompt(
        &ctx,
        json!({"task": "x", "peer": "deep", "workdir": file.to_string_lossy()}),
    )
    .await
    .expect_err("file workdir must error");
    assert!(err.contains("is not a directory"), "{err}");
    // Present-but-empty errors like other id args.
    let err = prompt(&ctx, json!({"task": "x", "peer": "deep", "workdir": "  "}))
        .await
        .expect_err("blank workdir must error");
    assert!(err.contains("must not be empty"), "{err}");
    // No arg and no template workdir: inherit the parent cwd; the slot
    // is free, so this start succeeds right after the failures.
    let ack = prompt(&ctx, json!({"task": "x", "peer": "deep"}))
        .await
        .expect("default cwd job");
    assert!(
        wait_injected(&fx.store, &fx.parent).await,
        "default job injected"
    );
    assert_eq!(fx.cwds(), vec![fx.parent_cwd.clone()]);
    let job_id = job_id_of(&ack);
    let session = fx.store.get_session(&job_id).unwrap().expect("session");
    assert_eq!(session.cwd, fx.parent_cwd.to_string_lossy());
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_workdir_acp_session_new_uses_template_dir() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("workdir-acp");
    let (fx, _ctx) = fixture("acp", None);
    let mut template = job_template(&record, &[]);
    template.workdir = Some(fx.tpl_dir.to_string_lossy().into_owned());
    let ctx = fx.ctx(template);
    let ack = prompt(&ctx, json!({"task": "review", "peer": "agy"}))
        .await
        .expect("acp job");
    assert_ne!(job_id_of(&ack), "");
    assert!(
        wait_injected(&fx.store, &fx.parent).await,
        "acp job injected"
    );
    let text = std::fs::read_to_string(&record).expect("fake acp record");
    let new_cwd = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v.get("method").and_then(Value::as_str) == Some("session/new"))
        .and_then(|v| {
            v.get("params")
                .and_then(|p| p.get("cwd"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .expect("session/new recorded");
    assert_eq!(Path::new(&new_cwd), fx.tpl_dir.as_path());
    let _ = std::fs::remove_file(&record);
}
