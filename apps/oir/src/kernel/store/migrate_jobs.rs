//! Legacy job-column inference (OIR-198): derives events.job_status /
//! job_ref and stamps missing sessions.spawn_event links from v7
//! payloads so the shared jobs rebuild produces the same projection
//! the v2 writers would have written.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::migrate_map::{Mapped, MappedEvent};

fn payload_json(ev: &MappedEvent) -> Option<Value> {
    serde_json::from_slice::<Value>(&ev.payload).ok()
}

fn job_id_of(payload: &Value) -> Option<&str> {
    payload
        .get("job_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Terminal report statuses, same vocabulary as
/// `kernel::peer::job_report::peer_job_status`.
fn report_status(raw: &str) -> &'static str {
    match raw {
        "completed" | "end_turn" | "" => "done",
        "cancelled" => "cancelled",
        "timeout" => "timeout",
        "killed" => "killed",
        _ => "error",
    }
}

fn bash_terminal(status: &str) -> Option<&'static str> {
    match status {
        "ok" | "completed" | "done" | "end_turn" => Some("done"),
        "cancelled" => Some("cancelled"),
        "timeout" => Some("timeout"),
        "killed" => Some("killed"),
        "" => None,
        _ => Some("error"),
    }
}

/// Status of a `bash_job` event from `payload.outcome`,
/// `payload.status` or `exit_code` (0 done, non-zero error, absent
/// running).
fn bash_status(ev: &MappedEvent) -> &'static str {
    let Some(payload) = payload_json(ev) else {
        return "running";
    };
    for key in ["outcome", "status"] {
        let Some(raw) = payload.get(key).and_then(Value::as_str) else {
            continue;
        };
        if let Some(status) = bash_terminal(raw) {
            return status;
        }
    }
    match payload.get("exit_code").and_then(Value::as_i64) {
        Some(0) => "done",
        Some(_) => "error",
        None => "running",
    }
}

/// Fills `job_status`/`job_ref` on every mapped event and stamps the
/// missing `spawn_event` link on child sessions (the v2 peer writer
/// stamps it back; the v7 store left it NULL). Orphan reports keep
/// both columns NULL and create no jobs row.
pub(super) fn apply_job_columns(mapped: &mut Mapped) {
    let session_ids: HashSet<&str> = mapped.sessions.iter().map(|s| s.id.as_str()).collect();
    let mut spawn_by_job: HashMap<String, i64> = HashMap::new();
    for ev in &mapped.events {
        if ev.kind != "agent_spawn" && ev.kind != "peer_spawn" {
            continue;
        }
        let Some(payload) = payload_json(ev) else {
            continue;
        };
        let Some(jid) = job_id_of(&payload) else {
            continue;
        };
        if session_ids.contains(jid) {
            spawn_by_job.entry(jid.to_owned()).or_insert(ev.id);
        }
    }
    for s in &mut mapped.sessions {
        if s.spawn_event.is_none() {
            s.spawn_event = spawn_by_job.get(s.id.as_str()).copied();
        }
    }
    let session_spawn: HashMap<String, i64> = mapped
        .sessions
        .iter()
        .filter_map(|s| s.spawn_event.map(|ev| (s.id.clone(), ev)))
        .collect();
    for ev in &mut mapped.events {
        let kind = ev.kind.clone();
        match kind.as_str() {
            "agent_spawn" | "peer_spawn" => {
                ev.job_status = Some("running".to_owned());
            }
            "bash_job" => {
                ev.job_status = Some(bash_status(ev).to_owned());
            }
            "agent_report" | "peer_report" => {
                let Some(payload) = payload_json(ev) else {
                    continue;
                };
                let Some(jid) = job_id_of(&payload) else {
                    continue;
                };
                let spawn = session_spawn
                    .get(jid)
                    .copied()
                    .or_else(|| spawn_by_job.get(jid).copied());
                let Some(spawn_id) = spawn else {
                    continue;
                };
                let raw = payload.get("status").and_then(Value::as_str).unwrap_or("");
                ev.job_ref = Some(spawn_id);
                ev.job_status = Some(report_status(raw).to_owned());
            }
            _ => {}
        }
    }
}
