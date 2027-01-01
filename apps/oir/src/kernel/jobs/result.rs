//! Shared job-result message rendering: `<agent-result …>` /
//! `<peer-result …>` text plus name validation and body escaping.
//! Pure functions over `JobKind`/`JobOutcome`; no store access.

use super::types::{JobKind, JobOutcome};

pub fn outcome_str(outcome: JobOutcome) -> &'static str {
    match outcome {
        JobOutcome::Ok => "ok",
        JobOutcome::Error => "error",
        JobOutcome::MaxTokens => "max_tokens",
        JobOutcome::Killed => "killed",
        JobOutcome::Timeout => "timeout",
    }
}

fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn escape_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for c in body.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn result_text(
    kind: JobKind,
    job_id: &str,
    name: &str,
    outcome: JobOutcome,
    body: &str,
) -> String {
    let tag = match kind {
        JobKind::Agent => "agent-result",
        JobKind::Peer => "peer-result",
        JobKind::Bash => "bash-result",
    };
    let mut out = format!("<{tag} job-id=\"{}\"", escape_attr(job_id));
    if !name.is_empty() {
        out.push_str(&format!(" name=\"{}\"", escape_attr(name)));
    }
    out.push_str(&format!(
        " outcome=\"{}\">\n{}\n</{tag}>",
        outcome_str(outcome),
        escape_body(body)
    ));
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/jobs/result_inline_tests.rs"]
mod tests;
