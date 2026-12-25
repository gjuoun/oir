use std::process::Stdio;
use std::sync::atomic::Ordering;

use tokio::process::Command as ProcessCommand;

use serde_json::Value;

use super::jobs::{JobStatus, first_line, registry};
use crate::tools::{ToolCtx, ToolOutput};

const DEFAULT_TAIL_LINES: usize = 50;

const MAX_TAIL_LINES: usize = 1000;

fn status_text(id: &str, tail_lines: usize) -> Result<String, String> {
    let (label, pid, command_first, output) = {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let job = reg
            .jobs
            .iter()
            .find(|j| j.id == id)
            .ok_or_else(|| format!("unknown job: {id}"))?;
        (
            job.status.label(),
            job.pid,
            first_line(&job.command).to_string(),
            job.output.clone(),
        )
    };
    let text_bytes = output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .text();
    let text = String::from_utf8_lossy(&text_bytes).into_owned();
    let tail: Vec<&str> = if tail_lines == 0 {
        Vec::new()
    } else {
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(tail_lines);
        lines[start..].to_vec()
    };
    let mut out = format!("[job {id} {label} pid {pid}] {command_first}");
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(&tail.join("\n"));
    }
    Ok(out)
}

fn list_text() -> String {
    let reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if reg.jobs.is_empty() {
        return "[no background jobs]".to_string();
    }
    reg.jobs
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

async fn kill_job(id: &str) -> Result<String, String> {
    let pid = {
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let job = reg
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| format!("unknown job: {id}"))?;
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
    #[cfg(not(unix))]
    {
        let _ = pid;
        return Err(format!("failed to kill process group for job {id}"));
    }
    #[allow(unreachable_code)]
    Ok(format!("[job {id} killed]"))
}

pub async fn process(input: &Value, _ctx: &ToolCtx) -> ToolOutput {
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "list" => ToolOutput::ok(list_text()),
        "status" => {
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
            match status_text(job_id, tail_lines) {
                Ok(text) => ToolOutput::ok(text),
                Err(err) => ToolOutput::err(err),
            }
        }
        "kill" => {
            let Some(job_id) = input.get("job_id").and_then(Value::as_str) else {
                return ToolOutput::err("job_id is required for process kill");
            };
            match kill_job(job_id).await {
                Ok(text) => ToolOutput::ok(text),
                Err(err) => ToolOutput::err(err),
            }
        }
        "" => ToolOutput::err("action is required (list, status, or kill)"),
        other => ToolOutput::err(format!(
            "unknown process action '{other}'; expected list, status, or kill"
        )),
    }
}
