//! Text rendering of `oir session show` session lines (split from render.rs).

use std::io::{self, Write};

use crate::client::daemon::proto::SessionLine;

/// Writes one session summary as key: value text lines.
pub(crate) fn write_session(out: &mut dyn Write, s: &SessionLine) -> io::Result<()> {
    writeln!(out, "id: {}", s.id)?;
    writeln!(out, "title: {}", s.title)?;
    writeln!(out, "cwd: {}", s.cwd)?;
    writeln!(out, "created: {}", s.created_ns)?;
    writeln!(out, "updated: {}", s.updated_ns)?;
    writeln!(out, "events: {}", s.events)?;
    writeln!(out, "state: {}", s.state)?;
    writeln!(
        out,
        "stop_reason: {}",
        s.stop_reason.as_deref().unwrap_or("-")
    )?;
    writeln!(out, "model: {}", s.model.as_deref().unwrap_or("-"))?;
    writeln!(
        out,
        "usage: input={} output={} cache_read={} cache_write={}",
        s.usage.input_tokens,
        s.usage.output_tokens,
        s.usage.cache_read_tokens,
        s.usage.cache_write_tokens
    )?;
    let cost = s
        .cost
        .map_or_else(|| "-".to_owned(), |c| format!("{:.6}", c.total));
    writeln!(out, "cost: {cost}")?;
    writeln!(
        out,
        "tool_calls: {} (errors {})",
        s.stats.tool_calls, s.stats.tool_errors
    )?;
    writeln!(
        out,
        "inner_tool_calls: {} (errors {})",
        s.stats.inner_tool_calls, s.stats.inner_tool_errors
    )?;
    writeln!(out, "poll_calls: {}", s.stats.poll_calls)?;
    writeln!(out, "retries: {}", s.stats.retries)?;
    writeln!(out, "steps: {}", s.stats.steps)?;
    let stop_reasons = if s.stats.stop_reasons.is_empty() {
        "-".to_owned()
    } else {
        s.stats
            .stop_reasons
            .iter()
            .map(|(reason, count)| format!("{reason}={count}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    writeln!(out, "stop_reasons: {stop_reasons}")?;
    if !s.peer_events.is_empty() {
        writeln!(out, "peer_events:")?;
        for ev in &s.peer_events {
            writeln!(out, "- {}: {}", ev.kind, ev.text)?;
        }
    }
    out.flush()
}
