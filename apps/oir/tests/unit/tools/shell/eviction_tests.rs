use super::jobs::{Job, JobStatus, eviction_position, push_job, registry};
use crate::tools::files::Capture;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;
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
#[allow(clippy::type_complexity)]
fn eviction_prefers_delivered_or_no_notify_over_older_undelivered() {
    // (id, notified, notify) per job, all Completed{0} unless noted.
    let done = JobStatus::Completed { exit_code: 0 };
    let cases: &[(&[(&str, JobStatus, bool, bool)], Option<usize>)] = &[
        (
            &[
                ("undelivered", done.clone(), false, true),
                ("delivered", done.clone(), true, true),
                ("nonotify", done.clone(), false, false),
            ],
            Some(1),
        ),
        (
            &[
                ("undelivered", done.clone(), false, true),
                ("nonotify", JobStatus::Killed { exit_code: 1 }, false, false),
            ],
            Some(1),
        ),
        (
            &[
                ("a", done.clone(), false, true),
                ("b", done.clone(), false, true),
            ],
            Some(0),
        ),
        (&[("r", JobStatus::Running, false, true)], None),
        (
            &[
                ("r", JobStatus::Running, true, false),
                ("d", done.clone(), true, true),
            ],
            Some(1),
        ),
    ];
    for (specs, expected) in cases {
        let jobs: Vec<Job> = specs
            .iter()
            .map(|(id, status, notified, notify)| job(id, status.clone(), *notified, *notify))
            .collect();
        assert_eq!(eviction_position(&jobs), *expected, "{specs:?}");
    }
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
    let __a0 = "true";
    let __a1 = 0;
    let __a2 = Some("evict-owner".to_owned());
    let __a3 = Arc::new(Mutex::new(Capture::default()));
    let __a4 = Arc::new(AtomicBool::new(false));
    let __a5 = true;
    let __a6 = Instant::now();
    let __t = push_job(__a0, __a1, __a2, __a3, __a4, __a5, __a6, None, false);
    let new_id = __t.expect("65th push evicts");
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
