use std::process::Stdio;
use std::sync::atomic::Ordering;

use tokio::process::Command as ProcessCommand;

use serde_json::Value;

use super::jobs::{JobStatus, first_line, registry};
use super::poll::{POLL_LIMIT_TEXT, poll_gate, record_tool_call};
use crate::tools::{ToolCtx, ToolOutput};

const DEFAULT_TAIL_LINES: usize = 50;
const MAX_TAIL_LINES: usize = 1000;

const RUNNING_HINT: &str = "[job still running — DO NOT POLL; end your turn and the completion arrives as a <bash-result job-id=\"…\"> message (with the last 50 lines / ≤6,000 chars of output)]";

fn poll_rejected(ctx: &ToolCtx) -> Option<ToolOutput> {
    let sid = ctx.session.as_deref()?;
    poll_gate(sid).then(|| ToolOutput::err(POLL_LIMIT_TEXT))
}

fn tail_lines_of(text: &str, tail_lines: usize) -> String {
    if tail_lines == 0 {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(tail_lines);
    lines[start..].join("\n")
}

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
    Some(tail_lines_of(&String::from_utf8_lossy(&bytes), tail_lines))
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

fn record_non_poll(ctx: &ToolCtx) {
    if let Some(sid) = ctx.session.as_deref() {
        record_tool_call(sid, false);
    }
}

fn status_text(id: &str, tail_lines: usize, owner: Option<&str>) -> Result<String, String> {
    let (label, pid, command_first, output, running) = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let job = reg
            .jobs
            .iter()
            .find(|j| j.id == id && j.owner.as_deref() == owner)
            .ok_or_else(|| format!("unknown job: {id}"))?;
        (
            job.status.label(),
            job.pid,
            first_line(&job.command).to_string(),
            job.output.clone(),
            matches!(job.status, JobStatus::Running),
        )
    };
    let text_bytes = output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .text();
    let text = String::from_utf8_lossy(&text_bytes).into_owned();
    let tail = tail_lines_of(&text, tail_lines);
    let mut out = format!("[job {id} {label} pid {pid}] {command_first}");
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(&tail);
    }
    if running {
        out.push('\n');
        out.push_str(RUNNING_HINT);
    }
    Ok(out)
}

fn list_text(owner: Option<&str>) -> String {
    let reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let visible: Vec<_> = reg
        .jobs
        .iter()
        .filter(|j| j.owner.as_deref() == owner)
        .collect();
    if visible.is_empty() {
        return "[no background jobs]".to_string();
    }
    visible
        .iter()
        .map(|job| {
            format!(
                "{}\t{}\tpid {}\t{}s\t{}",
                job.id,
                job.status.label(),
                job.pid,
                job.started.elapsed().as_secs(),
                first_line(&job.command)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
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
    #[cfg(unix)]
    {
        let group_target = format!("-{pid}");
        let killed = ProcessCommand::new("kill")
            .args(["-s", "KILL", "--", &group_target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success());
        if !killed {
            return Err(format!("failed to kill process group for job {id}"));
        }
    }
    #[cfg(windows)]
    {
        // No process-group signal on Windows: taskkill /T terminates the
        // whole tree rooted at the job pid (jobs spawn in a new process
        // group, see jobs::shell_command).
        let killed = ProcessCommand::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success());
        if !killed {
            return Err(format!("failed to kill process group for job {id}"));
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        return Err(format!("failed to kill process group for job {id}"));
    }
    #[allow(unreachable_code)]
    Ok(format!("[job {id} killed]"))
}

pub async fn process(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "list" => {
            if let Some(out) = poll_rejected(ctx) {
                return out;
            }
            ToolOutput::ok(list_text(ctx.session.as_deref()))
        }
        "status" => {
            if let Some(out) = poll_rejected(ctx) {
                return out;
            }
            let Some(job_id) = input.get("job_id").and_then(Value::as_str) else {
                return ToolOutput::err("job_id is required for process status");
            };
            let tail_lines = usize::try_from(
                input
                    .get("tail_lines")
                    .and_then(Value::as_u64)
                    .unwrap_or(DEFAULT_TAIL_LINES as u64)
                    .min(MAX_TAIL_LINES as u64),
            )
            .unwrap_or(MAX_TAIL_LINES);
            match status_text(job_id, tail_lines, ctx.session.as_deref()) {
                Ok(text) => ToolOutput::ok(text),
                Err(err) => ToolOutput::err(err),
            }
        }
        "kill" => {
            record_non_poll(ctx);
            let Some(job_id) = input.get("job_id").and_then(Value::as_str) else {
                return ToolOutput::err("job_id is required for process kill");
            };
            match kill_job_checked(job_id, ctx.session.as_deref()).await {
                Ok(text) => ToolOutput::ok(text),
                Err(err) => ToolOutput::err(err),
            }
        }
        "" => {
            record_non_poll(ctx);
            ToolOutput::err("action is required (list, status, or kill)")
        }
        other => {
            record_non_poll(ctx);
            ToolOutput::err(format!(
                "unknown process action '{other}'; expected list, status, or kill"
            ))
        }
    }
}
