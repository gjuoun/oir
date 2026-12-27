//! Peer module tests (fake ACP fixture driven).

use std::collections::BTreeMap;
use std::path::PathBuf;

#[path = "tests/acp_probe.rs"]
mod acp_probe;
#[path = "tests/hardening.rs"]
mod hardening;
#[path = "tests/job_cross.rs"]
mod job_cross;
#[path = "tests/job_limits.rs"]
mod job_limits;
#[path = "tests/job.rs"]
mod job_tests;
#[path = "tests/lifecycle.rs"]
mod lifecycle;
#[path = "tests/oir.rs"]
mod oir_tests;
#[path = "tests/real_agy.rs"]
mod real_agy;
#[path = "tests/registry.rs"]
mod registry;
#[path = "tests/steer_race.rs"]
mod steer_race;
#[path = "tests/template.rs"]
mod template;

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

pub(super) fn env_with(key: &str, value: &std::path::Path) -> BTreeMap<String, String> {
    BTreeMap::from([(key.to_owned(), value.to_string_lossy().into_owned())])
}
