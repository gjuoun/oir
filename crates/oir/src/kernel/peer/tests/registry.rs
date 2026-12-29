//! Registry bounds: per-parent completed cap and LRU idle eviction.

use super::super::job::{
    CompletedPeer, JobEntry, Registry, evict_idle, mirror_cancelled, mirror_registered,
    mirror_settled, push_completed,
};

fn done(parent: &str, job: &str) -> CompletedPeer {
    CompletedPeer {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        peer: "deep".to_owned(),
        status: "completed".to_owned(),
        name: String::new(),
        outcome: crate::kernel::jobs::JobOutcome::Ok,
        report: String::new(),
        transcript_path: String::new(),
        usage: serde_json::json!({}),
    }
}

fn entry(parent: &str, running: bool, touched: u64) -> JobEntry {
    JobEntry {
        peer: "deep".to_owned(),
        name: String::new(),
        parent_sid: parent.to_owned(),
        session: None,
        steer: None,
        running,
        cancel: None,
        queue: Vec::new(),
        touched,
        generation: 0,
    }
}

#[test]
fn completed_cap_is_per_parent_session() {
    let mut reg = Registry::default();
    for i in 0..70 {
        push_completed(&mut reg, done("p1", &format!("j{i}")));
    }
    push_completed(&mut reg, done("p2", "keep"));
    let p1: Vec<_> = reg
        .completed
        .iter()
        .filter(|c| c.parent_sid == "p1")
        .collect();
    assert_eq!(p1.len(), 64);
    assert_eq!(p1.first().unwrap().job_id, "j6");
    assert!(
        reg.completed
            .iter()
            .any(|c| c.parent_sid == "p2" && c.job_id == "keep")
    );
}

#[test]
fn mirror_lifecycle_rows_track_peer_turns() {
    let job = "peer-mirror-row-1";
    crate::kernel::jobs::remove(job);
    mirror_registered(job, "parent-mirror", "");
    let detail = crate::kernel::jobs::get(job).expect("mirrored row");
    assert_eq!(detail.kind, crate::kernel::jobs::JobKind::Peer);
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Running);
    assert_eq!(detail.owner_sid, "parent-mirror");
    assert!(
        detail
            .transcript
            .as_deref()
            .is_some_and(|t| t.contains("transcript"))
    );
    mirror_settled(job, "completed");
    let detail = crate::kernel::jobs::get(job).expect("settled row");
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Done);
    assert_eq!(detail.outcome, Some(crate::kernel::jobs::JobOutcome::Ok));
    // Continue re-enters running with a fresh row; a cancelled turn settles cancelled.
    mirror_registered(job, "parent-mirror", "");
    mirror_settled(job, "cancelled");
    let detail = crate::kernel::jobs::get(job).expect("cancelled row");
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Cancelled);
    assert_eq!(
        detail.outcome,
        Some(crate::kernel::jobs::JobOutcome::Killed)
    );
    mirror_cancelled(job, crate::kernel::jobs::JobOutcome::Error);
    let detail = crate::kernel::jobs::get(job).expect("row after late cancel");
    assert_eq!(
        detail.outcome,
        Some(crate::kernel::jobs::JobOutcome::Killed),
        "terminal outcome not overwritten"
    );
    crate::kernel::jobs::remove(job);
}

#[test]
fn peer_outcome_maps_statuses() {
    use super::super::job::peer_outcome;
    use crate::kernel::jobs::JobOutcome;
    assert_eq!(peer_outcome("completed"), JobOutcome::Ok);
    assert_eq!(peer_outcome(""), JobOutcome::Ok);
    assert_eq!(peer_outcome("end_turn"), JobOutcome::Ok);
    assert_eq!(peer_outcome("max_tokens"), JobOutcome::MaxTokens);
    assert_eq!(peer_outcome("cancelled"), JobOutcome::Killed);
    assert_eq!(peer_outcome("error"), JobOutcome::Error);
    assert_eq!(peer_outcome("max_turn_requests"), JobOutcome::Error);
    assert_eq!(peer_outcome("refusal"), JobOutcome::Error);
}

#[test]
fn peer_start_registers_queued_row() {
    use super::super::job::lock_registry;
    use super::super::job_ops::PeerCtx;
    use super::super::job_start::reserve_job;
    use std::sync::Arc;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let db =
        std::env::temp_dir().join(format!("oir-peer-queued-{}-{nanos}.db", std::process::id()));
    let store = crate::kernel::store::Store::open(&db).expect("store");
    let ctx = PeerCtx {
        store,
        parent_sid: "parent-queued".to_owned(),
        cwd: std::path::PathBuf::from("/tmp"),
        templates: Arc::new(Vec::new()),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
    };
    let job = "peer-queued-row-1";
    crate::kernel::jobs::remove(job);
    let cancel = tokio_util::sync::CancellationToken::new();
    reserve_job(&ctx, job, "agy", "", &cancel).expect("reserve");
    let row = crate::kernel::jobs::get(job).expect("queued row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Queued);
    mirror_registered(job, "parent-queued", "");
    let row = crate::kernel::jobs::get(job).expect("running row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Running);
    assert!(
        row.transcript
            .as_deref()
            .is_some_and(|t| t.contains("transcript")),
        "{row:?}"
    );
    lock_registry().jobs.remove(job);
    crate::kernel::jobs::remove(job);
}
#[test]
fn idle_eviction_is_lru_and_keeps_running_jobs() {
    let mut reg = Registry::default();
    for i in 0..511u64 {
        reg.jobs.insert(format!("j{i}"), entry("p", false, i));
    }
    reg.jobs.insert("live".to_owned(), entry("p", true, 0));
    let evicted = evict_idle(&mut reg);
    assert_eq!(evicted.len(), 1);
    assert_eq!(reg.jobs.len(), 511);
    assert!(!reg.jobs.contains_key("j0"), "oldest idle entry evicted");
    assert!(reg.jobs.contains_key("live"), "running entry kept");
    assert!(reg.jobs.contains_key("j510"));
}
