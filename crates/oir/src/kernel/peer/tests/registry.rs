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
        report: String::new(),
        transcript_path: String::new(),
        usage: serde_json::json!({}),
    }
}

fn entry(parent: &str, running: bool, touched: u64) -> JobEntry {
    JobEntry {
        peer: "deep".to_owned(),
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
    mirror_registered(job, "parent-mirror");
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
    mirror_registered(job, "parent-mirror");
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
