use std::sync::atomic::Ordering;

use super::jobs::{JobStatus, registry};

/// Raw output tail for an owner-checked bash job (job_status body).
pub fn bash_tail_for_owner(owner: &str, id: &str, tail_lines: usize) -> Option<String> {
    let output = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let job = reg
            .jobs
            .iter()
            .find(|j| j.id == id && j.owner.as_deref() == Some(owner))?;
        job.output.clone()
    };
    let bytes = output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .text();
    Some(super::tail::tail_lines(
        &String::from_utf8_lossy(&bytes),
        tail_lines,
    ))
}

/// Owner-checked bash kill for job_kill: rechecks job.owner, then the
/// existing process-group kill; finished jobs keep the existing error.
pub async fn kill_bash_for_owner(owner: &str, id: &str) -> Result<String, String> {
    kill_job_checked(id, Some(owner)).await
}

/// Synchronous cascade kill: owner-checked, snapshots the pid under the
/// shell lock, then SIGKILLs the whole process group outside it.
pub fn kill_for_owner(owner: &str, id: &str, suppress_notify: bool) -> bool {
    let pid = {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(job) = reg
            .jobs
            .iter_mut()
            .find(|j| j.id == id && j.owner.as_deref() == Some(owner))
        else {
            return false;
        };
        if !matches!(job.status, JobStatus::Running) {
            return false;
        }
        job.kill_requested.store(true, Ordering::SeqCst);
        if suppress_notify {
            job.notify = false;
            job.notified = true;
        }
        job.pid
    };
    super::blocking::kill_group_sync(pid);
    // S4 + L3: settle synchronously in one fresh shell lock that
    // re-reads job.foreground (promote racing the kill is safe).
    let _ = super::finish::finish_after_kill(id, -1);
    true
}

/// Synchronously kill every running bash job's process group (daemon
/// shutdown): snapshot ids/pids under the lock, kill outside it, then
/// settle each row cancelled/killed so shutdown leaves no orphan.
pub fn kill_all_live_bash() {
    let jobs: Vec<(String, u32)> = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.jobs
            .iter()
            .filter(|j| matches!(j.status, JobStatus::Running))
            .map(|j| {
                j.kill_requested.store(true, Ordering::SeqCst);
                (j.id.clone(), j.pid)
            })
            .collect()
    };
    for (id, pid) in jobs {
        super::blocking::kill_group_sync(pid);
        let _ = super::finish::record_finished(&id, -1, true);
    }
}

async fn kill_job_checked(id: &str, owner: Option<&str>) -> Result<String, String> {
    let pid = {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let job = reg
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| format!("unknown job \"{id}\""))?;
        if job.owner.as_deref() != owner {
            return Err(format!("unknown job \"{id}\""));
        }
        if let JobStatus::Running = job.status {
            job.kill_requested.store(true, Ordering::SeqCst);
            job.pid
        } else {
            return Err(format!(
                "job {id} already finished ({})",
                job.status.label()
            ));
        }
    };
    if !super::kill_process_group(pid).await {
        return Err(format!("failed to kill process group for job {id}"));
    }
    Ok(format!("[job {id} killed]"))
}
