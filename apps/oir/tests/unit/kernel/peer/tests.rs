//! Peer module tests (fake ACP fixture driven).
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
#[path = "tests/acp.rs"]
mod acp;
#[path = "tests/events.rs"]
mod events;
#[path = "tests/hardening.rs"]
mod hardening;
#[path = "tests/job_cross.rs"]
mod job_cross;
#[path = "tests/job_limits.rs"]
mod job_limits;
#[path = "tests/job.rs"]
mod job_tests;
#[path = "tests/job_timeout.rs"]
mod job_timeout;
#[path = "tests/lifecycle.rs"]
mod lifecycle;
#[path = "tests/real_agy.rs"]
mod real_agy;
#[path = "tests/registry.rs"]
mod registry;
#[path = "tests/stderr.rs"]
mod stderr;
#[path = "tests/steer_acp.rs"]
mod steer_acp;
#[path = "tests/support.rs"]
mod support;
#[path = "tests/template.rs"]
mod template;
#[path = "tests/workdir.rs"]
mod workdir;
use crate::kernel::jobs::JobOutcome;
use crate::kernel::peer::job::CompletedPeer;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use crate::kernel::peer::{PeerSession, job_test_gate, transcript};
use crate::kernel::store::{SessionOptions, Store, StoreError};
use support::*;
pub(super) fn fixture_command() -> Vec<String> {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/unit/kernel/peer/tests/fake_acp.mjs"
    )
    .to_owned();
    vec!["bun".to_owned(), "run".to_owned(), script]
}
pub(super) fn parent_session(store: &Store) -> String {
    let opts = SessionOptions::default();
    store
        .clone()
        .create_session("/tmp", opts)
        .expect("parent session")
}
/// Start a fake-ACP PeerSession with the shared temp-dir cwd.
pub(super) async fn start_peer(
    template: PeerTemplate,
    transcript_tag: &str,
) -> Result<PeerSession, String> {
    let transcript = transcript_path(transcript_tag);
    PeerSession::start(template, &std::env::temp_dir(), transcript).await
}
/// Start a fake-ACP PeerSession with an explicit transcript path.
pub(super) async fn start_peer_path(
    template: PeerTemplate,
    transcript: PathBuf,
) -> Result<PeerSession, String> {
    PeerSession::start(template, &std::env::temp_dir(), transcript).await
}
/// A completed-peer report with the usual test defaults.
pub(super) fn completed_peer(
    parent: &str,
    job: &str,
    peer: &str,
    name: &str,
    report: &str,
) -> CompletedPeer {
    CompletedPeer {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        peer: peer.to_owned(),
        status: "completed".to_owned(),
        name: name.to_owned(),
        outcome: JobOutcome::Ok,
        report: report.to_owned(),
        transcript_path: String::new(),
        usage: serde_json::json!({}),
        wake: false,
    }
}
/// Parse the job id out of a peer ack JSON string.
pub(super) fn job_id_of(ack: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(ack).map_err(|e| e.to_string())?;
    let id = v["job_id"].as_str().map(ToOwned::to_owned);
    id.ok_or_else(|| "job id missing".to_owned())
}
/// Open the store at `record_path(tag)` and create its parent session.
pub(super) fn store_parent(tag: &str) -> Result<(Store, String), StoreError> {
    let store = Store::open(record_path(tag))?;
    let parent = parent_session(&store);
    Ok((store, parent))
}
pub(super) fn record_path(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("oir-peer-{tag}-{}-{nanos}.jsonl", std::process::id());
    std::env::temp_dir().join(name)
}
/// Transcript path for tests that start a PeerSession directly:
/// under `<temp_dir>/oir/` (a private per-user directory), never the
/// host config dir — `open_private` rejects a world-writable parent
/// such as Linux's root-owned `/tmp`.
pub(super) fn transcript_path(tag: &str) -> PathBuf {
    let name = record_path(tag).file_name().map_or_else(
        || format!("peer-{tag}-transcript.jsonl"),
        |n| n.to_string_lossy().replace(".jsonl", ".transcript.jsonl"),
    );
    std::env::temp_dir().join("oir").join(name)
}
/// Serializes job-level tests AND points transcript resolution at a
/// private temp root (removed on drop), so `cargo test` never writes
/// into the host's `$HOME/.config/oir/transcripts/`.
pub(crate) struct JobGate {
    _guard: std::sync::MutexGuard<'static, ()>,
    root: PathBuf,
}
impl Drop for JobGate {
    fn drop(&mut self) {
        transcript::set_test_transcript_root(None);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
/// Acquire the peer job test gate with a temp transcript root in place.
pub(crate) fn job_gate(tag: &str) -> JobGate {
    let guard = job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = record_path(&format!("txroot-{tag}")).with_extension("d");
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(&root).expect("transcript root");
    transcript::set_test_transcript_root(Some(root.clone()));
    JobGate {
        _guard: guard,
        root,
    }
}
pub(super) fn env_with(key: &str, value: &std::path::Path) -> BTreeMap<String, String> {
    BTreeMap::from([(key.to_owned(), value.to_string_lossy().into_owned())])
}
pub(super) fn peer_template(
    record: &std::path::Path,
    mode: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    cfg_mode: Option<&str>,
    extra: &[(&str, &str)],
) -> PeerTemplate {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    let __a0 = "FAKE_ACP_RECORD".to_owned();
    env.insert(__a0, record.to_string_lossy().into_owned());
    if let Some(mode) = mode {
        env.insert("FAKE_ACP_MODE".to_owned(), mode.to_owned());
    }
    for (k, v) in extra {
        env.insert((*k).to_owned(), (*v).to_owned());
    }
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        mode: cfg_mode.map(str::to_owned),
        description: "fake agy".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}
pub(super) fn peer_ctx(
    store: Store,
    parent: &str,
    template: PeerTemplate,
    max_parallel: u32,
) -> PeerCtx {
    PeerCtx {
        store,
        parent_sid: parent.to_owned(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![template]),
        errors: Arc::new(Vec::new()),
        max_parallel,
    }
}
