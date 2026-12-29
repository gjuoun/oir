//! Unified job_list/job_status/job_kill handlers (store-aware, turn-loop
//! path): only ever sees the calling session's own jobs.

use super::agent_control::kill_agent;
use super::*;
use crate::kernel::jobs::{JobDetail, JobKind, JobState};

const DEFAULT_TAIL_LINES: usize = 50;
const MAX_TAIL_LINES: usize = 1000;
const RUNNING_HINT: &str =
    "[still running — do not poll; end your turn and the completion arrives as a result message]";

fn kind_name(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Bash => "bash",
        JobKind::Agent => "agent",
        JobKind::Peer => "peer",
    }
}
fn state_name(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Done => "done",
        JobState::Cancelled => "cancelled",
    }
}
fn unknown(id: &str) -> String {
    format!("unknown job \"{id}\"")
}

/// One line per owned job: id, kind, state, elapsed secs, name.
pub(super) fn job_list(parent_sid: &str) -> Result<String, String> {
    if crate::tools::shell::poll_gate(parent_sid) {
        return Err(crate::tools::shell::POLL_LIMIT_TEXT.to_owned());
    }
    let rows = crate::kernel::jobs::list_for_owner(parent_sid);
    if rows.is_empty() {
        return Ok("[no jobs]".to_owned());
    }
    Ok(rows
        .iter()
        .map(|r| {
            format!(
                "{}\t{}\t{}\t{}s\t{}",
                r.id,
                kind_name(r.kind),
                state_name(r.state),
                r.elapsed_ms / 1000,
                r.name
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn last_lines(text: &str, n: usize) -> String {
    if n == 0 {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

fn event_text(payload: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(payload) else {
        return String::new();
    };
    if let Some(t) = v.get("text").and_then(Value::as_str) {
        return t.to_owned();
    }
    let mut out = String::new();
    if let Some(content) = v.get("content").and_then(Value::as_array) {
        for blk in content {
            if blk.get("type").and_then(Value::as_str) == Some("text")
                && let Some(t) = blk.get("text").and_then(Value::as_str)
            {
                out.push_str(t);
                out.push('\n');
            }
        }
    }
    out.trim_end_matches('\n').to_owned()
}

fn agent_tail(store: &Store, job_id: &str, n: usize) -> Result<String, String> {
    let events = store
        .head_path(job_id)
        .map_err(|e| format!("store error: {e}"))?;
    let mut parts: Vec<String> = Vec::new();
    for ev in &events {
        if ev.kind == kind::USER || ev.kind == kind::ASSISTANT {
            let t = event_text(&ev.payload);
            if !t.is_empty() {
                parts.push(t);
            }
        }
    }
    Ok(last_lines(&parts.join("\n"), n))
}

fn peer_tail(store: &Store, job_id: &str, n: usize) -> Result<String, String> {
    let events = store
        .head_path(job_id)
        .map_err(|e| format!("store error: {e}"))?;
    let mut parts: Vec<String> = Vec::new();
    for ev in &events {
        if ev.kind == kind::PEER_TURN {
            let Ok(v) = serde_json::from_str::<Value>(&ev.payload) else {
                continue;
            };
            for field in ["task", "report"] {
                if let Some(t) = v.get(field).and_then(Value::as_str)
                    && !t.is_empty()
                {
                    parts.push(t.to_owned());
                }
            }
        }
    }
    Ok(last_lines(&parts.join("\n"), n))
}

/// Inspect one owned job: header, present fields, then a live tail read
/// from the child session store (bash: shell capture). Missing and
/// foreign-owned ids return the same unknown-job error.
pub(super) fn job_status(
    store: &Store,
    parent_sid: &str,
    id: &str,
    tail_lines: usize,
) -> Result<String, String> {
    if crate::tools::shell::poll_gate(parent_sid) {
        return Err(crate::tools::shell::POLL_LIMIT_TEXT.to_owned());
    }
    let row: JobDetail =
        crate::kernel::jobs::get_for_owner(parent_sid, id).ok_or_else(|| unknown(id))?;
    let n = tail_lines.min(MAX_TAIL_LINES);
    let mut out = format!(
        "[job {id} {} {} elapsed {}s]",
        kind_name(row.kind),
        state_name(row.state),
        row.elapsed_ms / 1000
    );
    if let Some(o) = row.outcome {
        out.push_str(&format!("\noutcome {o:?}"));
    }
    if let Some(c) = row.exit_code {
        out.push_str(&format!("\nexit_code {c}"));
    }
    if !row.name.is_empty() {
        out.push_str(&format!("\nname {}", row.name));
    }
    if let Some(t) = &row.transcript {
        out.push_str(&format!("\ntranscript {t}"));
    }
    let tail = match row.kind {
        JobKind::Bash => {
            crate::tools::shell::bash_tail_for_owner(parent_sid, id, n).unwrap_or_default()
        }
        JobKind::Agent => agent_tail(store, id, n)?,
        JobKind::Peer => peer_tail(store, id, n)?,
    };
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(&tail);
    }
    if matches!(row.state, JobState::Queued | JobState::Running) {
        out.push('\n');
        out.push_str(RUNNING_HINT);
    }
    Ok(out)
}

/// Kill one owned job by kind. Poll accounting: kills record non-poll.
pub(super) async fn job_kill(
    store: &mut Store,
    parent_sid: &str,
    id: &str,
) -> Result<String, String> {
    crate::tools::shell::record_tool_call(parent_sid, false);
    let row = crate::kernel::jobs::get_for_owner(parent_sid, id).ok_or_else(|| unknown(id))?;
    let live = matches!(row.state, JobState::Queued | JobState::Running);
    match row.kind {
        JobKind::Bash => {
            if live {
                crate::kernel::jobs::pre_kill(id);
            }
            crate::tools::shell::kill_bash_for_owner(parent_sid, id).await
        }
        JobKind::Agent => kill_agent(store, parent_sid, id),
        JobKind::Peer => {
            let res = crate::kernel::peer::kill_by_id(parent_sid, id);
            if live && res.is_ok() {
                crate::kernel::jobs::kill_owned_silent(id, crate::kernel::jobs::JobOutcome::Killed);
                crate::kernel::jobs::discard_live_target(id);
            }
            res
        }
    }
}

fn required_id(input: &Value, tool: &str) -> Result<String, String> {
    input
        .get("job_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("job_id is required for {tool}"))
}

fn parse_tail(input: &Value) -> usize {
    let n = input
        .get("tail_lines")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| default_tail_lines() as u64);
    usize::try_from(n.min(MAX_TAIL_LINES as u64)).unwrap_or(MAX_TAIL_LINES)
}

/// Dispatch job_* and the process alias (translated by action) to the
/// handlers above. Poll accounting lives in the handlers; unknown
/// process actions keep the existing process error texts and record
/// a non-poll call.
pub(super) async fn run_job_tool(
    store: &mut Store,
    parent_sid: &str,
    name: &str,
    input: &Value,
) -> Result<String, String> {
    match name {
        "job_list" => job_list(parent_sid),
        "job_status" => job_status(
            store,
            parent_sid,
            &required_id(input, "job_status")?,
            parse_tail(input),
        ),
        "job_kill" => job_kill(store, parent_sid, &required_id(input, "job_kill")?).await,
        "process" => match input.get("action").and_then(Value::as_str).unwrap_or("") {
            "list" => job_list(parent_sid),
            "status" => job_status(
                store,
                parent_sid,
                &required_id(input, "process status")?,
                parse_tail(input),
            ),
            "kill" => job_kill(store, parent_sid, &required_id(input, "process kill")?).await,
            "" => {
                crate::tools::shell::record_tool_call(parent_sid, false);
                Err("action is required (list, status, or kill)".to_owned())
            }
            other => {
                crate::tools::shell::record_tool_call(parent_sid, false);
                Err(format!(
                    "unknown process action '{other}'; expected list, status, or kill"
                ))
            }
        },
        other => Err(format!("unknown job tool {other:?}")),
    }
}

/// Codemode-inner adapter: run a job tool and shape the result as a
/// dispatch payload (the ordinary inner branch's currency).
pub(super) async fn run_job_tool_payload(
    mut store: Store,
    sid: &str,
    name: &str,
    input: &Value,
) -> crate::kernel::dispatch::ToolResultPayload {
    let (content, is_error) = match run_job_tool(&mut store, sid, name, input).await {
        Ok(c) => (c, false),
        Err(c) => (c, true),
    };
    crate::kernel::dispatch::ToolResultPayload {
        tool_use_id: "__codemode_inner__".to_owned(),
        name: name.to_owned(),
        content,
        is_error,
        images: Vec::new(),
        stats: crate::kernel::stats::InnerStats::default(),
    }
}

pub(super) fn default_tail_lines() -> usize {
    DEFAULT_TAIL_LINES
}
