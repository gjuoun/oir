//! Peer module tests (fake ACP fixture driven).

use std::collections::BTreeMap;
use std::path::PathBuf;

#[path = "tests/acp_probe.rs"]
mod acp_probe;
#[path = "tests/acp_reader.rs"]
mod acp_reader;
#[path = "tests/config_options.rs"]
mod config_options;
#[path = "tests/events.rs"]
mod events;
#[path = "tests/events_job.rs"]
mod events_job;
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
#[path = "tests/jobs_projection.rs"]
mod jobs_projection;
#[path = "tests/lifecycle.rs"]
mod lifecycle;
#[path = "tests/peer_guard.rs"]
mod peer_guard;
#[path = "tests/real_agy.rs"]
mod real_agy;
#[path = "tests/registry.rs"]
mod registry;
#[path = "tests/stderr.rs"]
mod stderr;
#[path = "tests/steer_acp.rs"]
mod steer_acp;
#[path = "tests/steer_race.rs"]
mod steer_race;
#[path = "tests/template.rs"]
mod template;
#[path = "tests/workdir.rs"]
mod workdir;

pub(super) fn fixture_command() -> Vec<String> {
    vec![
        "bun".to_owned(),
        "run".to_owned(),
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/kernel/peer/tests/fake_acp.mjs"
        )
        .to_owned(),
    ]
}

pub(super) fn record_path(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "oir-peer-{tag}-{}-{nanos}.jsonl",
        std::process::id()
    ))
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
        crate::kernel::peer::transcript::set_test_transcript_root(None);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Acquire the peer job test gate with a temp transcript root in place.
pub(crate) fn job_gate(tag: &str) -> JobGate {
    let guard = crate::kernel::peer::job_test_gate()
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
    crate::kernel::peer::transcript::set_test_transcript_root(Some(root.clone()));
    JobGate {
        _guard: guard,
        root,
    }
}

pub(super) fn env_with(key: &str, value: &std::path::Path) -> BTreeMap<String, String> {
    BTreeMap::from([(key.to_owned(), value.to_string_lossy().into_owned())])
}
