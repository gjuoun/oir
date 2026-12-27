//! One `type: oir` peer turn (split from peer_host.rs for the
//! 300-line gate): config resolution with template overrides, the
//! run lease, turn loop with tail steers, usage accumulation across
//! rounds, and transcript lines.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::config::CliOverrides;
use crate::kernel::peer::{OirTurnOutcome, OirTurnRequest};

use super::proto::{Line, UsageLine};
use super::session_turn::{prepare_turn, run_one_turn};
use super::shared::Shared;

struct Captured {
    stop_reason: Option<String>,
    is_error: bool,
    error: Option<String>,
    result: String,
    usage: UsageLine,
}

/// Collects per-round results from the turn emit callback; the pending
/// prompt text is consumed by the next result line.
struct Sink {
    rounds: Vec<(String, Captured)>,
    pending: Option<String>,
    error_line: Option<String>,
}

impl Sink {
    fn push(&mut self, line: Line) {
        match line {
            Line::Result {
                stop_reason,
                is_error,
                error,
                result,
                usage,
                ..
            } => {
                if let Some(prompt) = self.pending.take() {
                    self.rounds.push((
                        prompt,
                        Captured {
                            stop_reason,
                            is_error,
                            error,
                            result,
                            usage,
                        },
                    ));
                }
            }
            Line::Error { message, .. } => self.error_line = Some(message),
            _ => {}
        }
    }
}

fn usage_json(u: &UsageLine) -> Value {
    json!({
        "input_tokens": u.input_tokens,
        "output_tokens": u.output_tokens,
        "cache_read_tokens": u.cache_read_tokens,
        "cache_write_tokens": u.cache_write_tokens,
        "external": true,
    })
}

fn zero_usage() -> Value {
    json!({
        "input_tokens": 0,
        "output_tokens": 0,
        "cache_read_tokens": 0,
        "cache_write_tokens": 0,
        "external": true,
    })
}

fn round_status(cap: &Captured, cancelled: bool) -> String {
    if cancelled || cap.stop_reason.as_deref() == Some("cancelled") {
        "cancelled".to_owned()
    } else if cap.is_error {
        "error".to_owned()
    } else {
        match cap.stop_reason.as_deref() {
            None | Some("" | "end_turn" | "stop") => "completed".to_owned(),
            Some(other) => other.to_owned(),
        }
    }
}

pub(super) async fn run_oir_turn(
    shared: &Arc<Shared>,
    env: &BTreeMap<String, String>,
    request: OirTurnRequest,
    cancel: CancellationToken,
) -> Result<OirTurnOutcome, String> {
    let overrides = CliOverrides {
        model: request.model.clone(),
        effort: request.effort.clone(),
        ..CliOverrides::default()
    };
    let mut cfg = (*shared
        .config(&request.cwd, &overrides, env)
        .map_err(|e| format!("peer session config: {e}"))?)
    .clone();
    // A type: oir peer session never gets peer tools: no recursive
    // peers (it would otherwise be able to spawn peers of its own).
    cfg.peer_templates = Arc::new(Vec::new());
    cfg.peer_errors = Arc::new(Vec::new());
    if let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let store = shared
        .store(&cfg)
        .map_err(|e| format!("open store: {e:?}"))?;
    let lease = shared
        .sessions
        .begin_run(&request.session_id)
        .map_err(|e| format!("peer session {}: {e}", request.session_id))?;
    if cancel.is_cancelled() {
        drop(lease);
        return Ok(OirTurnOutcome {
            session_id: request.session_id,
            status: "cancelled".to_owned(),
            stop_reason: "cancelled".to_owned(),
            report: String::new(),
            usage: zero_usage(),
            transcript: Vec::new(),
        });
    }
    let watcher = {
        let token = lease.token.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            cancel.cancelled().await;
            token.cancel();
        })
    };
    // One entry per turn round (prompt text + its result line), so a
    // tail steer adds a round instead of overwriting the first one.
    let mut sink = Sink {
        rounds: Vec::new(),
        pending: Some(request.prompt.clone()),
        error_line: None,
    };
    let sid = request.session_id.clone();
    let start_error =
        match prepare_turn(&cfg, shared, &sid, store, &mut |line| sink.push(line)).await {
            Some(mut ctx) => {
                // Turns queued through next_or_finish cover steers that
                // arrive after the loop's last step boundary (the tail
                // between the final step and the lease drop).
                let mut text = request.prompt.clone();
                loop {
                    run_one_turn(&mut ctx, &text, &lease.token, &mut |line| sink.push(line)).await;
                    if cancel.is_cancelled() || lease.token.is_cancelled() {
                        break;
                    }
                    match shared.sessions.next_or_finish(&sid, lease.id) {
                        Some(next) => {
                            text = next.clone();
                            sink.pending = Some(next);
                        }
                        None => break,
                    }
                }
                None
            }
            None => Some(
                sink.error_line
                    .clone()
                    .unwrap_or_else(|| "peer session could not start a turn".to_owned()),
            ),
        };
    watcher.abort();
    drop(lease);
    let rounds = &sink.rounds;
    let (status, stop_reason, report, usage) = if let Some((_, last)) = rounds.last() {
        let mut input = 0u64;
        let mut output = 0u64;
        let mut cache_read = 0u64;
        let mut cache_write = 0u64;
        let mut reports: Vec<&str> = Vec::new();
        let mut error_msg: Option<String> = None;
        for (_, cap) in rounds {
            input += cap.usage.input_tokens;
            output += cap.usage.output_tokens;
            cache_read += cap.usage.cache_read_tokens;
            cache_write += cap.usage.cache_write_tokens;
            if !cap.result.is_empty() {
                reports.push(&cap.result);
            }
            if cap.is_error {
                error_msg = Some(cap.error.clone().unwrap_or_else(|| cap.result.clone()));
            }
        }
        let usage = json!({
            "input_tokens": input,
            "output_tokens": output,
            "cache_read_tokens": cache_read,
            "cache_write_tokens": cache_write,
            "external": true,
        });
        let stop_reason = last.stop_reason.clone().unwrap_or_default();
        let status = round_status(last, cancel.is_cancelled());
        let report = if status == "error" {
            error_msg.unwrap_or_else(|| reports.join("\n\n"))
        } else {
            reports.join("\n\n")
        };
        (status, stop_reason, report, usage)
    } else {
        (
            "error".to_owned(),
            String::new(),
            start_error
                .or(sink.error_line.clone())
                .unwrap_or_else(|| "peer turn produced no result".to_owned()),
            zero_usage(),
        )
    };
    let mut transcript = Vec::new();
    for (prompt, cap) in rounds {
        transcript.push(json!({ "type": "prompt", "text": prompt }).to_string());
        transcript.push(
            json!({
                "type": "result",
                "status": round_status(cap, cancel.is_cancelled()),
                "stop_reason": cap.stop_reason.clone().unwrap_or_default(),
                "report": cap.result,
                "usage": usage_json(&cap.usage),
            })
            .to_string(),
        );
    }
    if rounds.is_empty() {
        transcript.push(json!({ "type": "prompt", "text": request.prompt }).to_string());
        transcript.push(
            json!({
                "type": "result",
                "status": status,
                "stop_reason": stop_reason,
                "report": report,
                "usage": usage,
            })
            .to_string(),
        );
    }
    Ok(OirTurnOutcome {
        session_id: request.session_id,
        status,
        stop_reason,
        report,
        usage,
        transcript,
    })
}
