use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::jobs::{Job, JobStatus, eviction_position, push_job, registry};
use crate::tools::files::Capture;

fn job(id: &str, status: JobStatus, notified: bool, notify: bool) -> Job {
    Job {
        id: id.to_owned(),
        pid: 0,
        command: "true".to_owned(),
        owner: Some("evict-owner".to_owned()),
        started: Instant::now(),
        status,
        output: Arc::new(Mutex::new(Capture::default())),
        kill_requested: Arc::new(AtomicBool::new(false)),
        timed_out: false,
        notified,
        notify,
        foreground: false,
    }
}

#[test]
fn eviction_prefers_delivered_or_no_notify_over_older_undelivered() {
    let jobs = vec![
        job(
            "undelivered",
            JobStatus::Completed { exit_code: 0 },
            false,
            true,
        ),
        job(
            "delivered",
            JobStatus::Completed { exit_code: 0 },
            true,
            true,
        ),
        job(
            "nonotify",
            JobStatus::Completed { exit_code: 0 },
            false,
            false,
        ),
    ];
    assert_eq!(eviction_position(&jobs), Some(1));
    let jobs = vec![
        job(
            "undelivered",
            JobStatus::Completed { exit_code: 0 },
            false,
            true,
        ),
        job("nonotify", JobStatus::Killed { exit_code: 1 }, false, false),
    ];
    assert_eq!(eviction_position(&jobs), Some(1));
    let jobs = vec![
        job("a", JobStatus::Completed { exit_code: 0 }, false, true),
        job("b", JobStatus::Completed { exit_code: 0 }, false, true),
    ];
    assert_eq!(eviction_position(&jobs), Some(0));
    let jobs = vec![job("r", JobStatus::Running, false, true)];
    assert_eq!(eviction_position(&jobs), None);
    let jobs = vec![
        job("r", JobStatus::Running, true, false),
        job("d", JobStatus::Completed { exit_code: 0 }, true, true),
    ];
    assert_eq!(eviction_position(&jobs), Some(1));
}

#[test]
fn push_job_at_capacity_evicts_finished_and_unmirrors() {
    let mut synthetic: Vec<String> = Vec::new();
    {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut n = 0;
        while reg.jobs.len() < 64 {
            let id = format!("jevictfill{n}");
            n += 1;
            if reg.jobs.iter().any(|j| j.id == id) {
                continue;
            }
            reg.jobs.push(job(&id, JobStatus::Running, false, true));
            synthetic.push(id);
        }
    }
    if let Some(first) = synthetic.first().cloned() {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(j) = reg.jobs.iter_mut().find(|j| j.id == first) {
            j.status = JobStatus::Completed { exit_code: 0 };
            j.notified = true;
        }
    }
    let before: Vec<String> = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.jobs.iter().map(|j| j.id.clone()).collect()
    };
    let new_id = push_job(
        "true",
        0,
        Some("evict-owner".to_owned()),
        Arc::new(Mutex::new(Capture::default())),
        Arc::new(AtomicBool::new(false)),
        true,
        std::time::Instant::now(),
        None,
        false,
    )
    .expect("65th push evicts");
    let after: Vec<String> = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(reg.jobs.len(), 64);
        reg.jobs.iter().map(|j| j.id.clone()).collect()
    };
    assert!(after.contains(&new_id));
    let missing: Vec<&String> = before.iter().filter(|id| !after.contains(id)).collect();
    assert_eq!(missing.len(), 1, "exactly one evicted: {missing:?}");
    assert!(crate::kernel::jobs::get(missing[0]).is_none());
    {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.jobs
            .retain(|j| !synthetic.contains(&j.id) && j.id != new_id);
    }
    for id in synthetic.iter().chain(std::iter::once(&new_id)) {
        crate::kernel::jobs::remove(id);
    }
}
