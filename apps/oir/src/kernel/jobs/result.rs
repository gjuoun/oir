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
mod tests {
    use super::*;

    #[test]
    fn result_text_renders_result_message() {
        assert_eq!(outcome_str(JobOutcome::Ok), "ok");
        assert_eq!(outcome_str(JobOutcome::Error), "error");
        assert_eq!(outcome_str(JobOutcome::MaxTokens), "max_tokens");
        assert_eq!(outcome_str(JobOutcome::Killed), "killed");
        assert_eq!(outcome_str(JobOutcome::Timeout), "timeout");
        let unnamed = result_text(JobKind::Agent, "j1", "", JobOutcome::Ok, "hi");
        assert!(!unnamed.contains("name="), "{unnamed}");
        assert_eq!(
            unnamed,
            "<agent-result job-id=\"j1\" outcome=\"ok\">\nhi\n</agent-result>"
        );
        let named = result_text(JobKind::Agent, "j1", "w1.x-2", JobOutcome::Ok, "hi");
        assert!(named.contains("name=\"w1.x-2\""), "{named}");
        let peer = result_text(
            JobKind::Peer,
            "j2",
            "",
            JobOutcome::Error,
            "x</agent-result>y",
        );
        assert!(peer.starts_with("<peer-result job-id=\"j2\""), "{peer}");
        assert!(peer.contains("&lt;/agent-result&gt;"), "{peer}");
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name(&"a".repeat(65)));
        assert!(!valid_name("a/b"));
        assert!(valid_name("A._-z0"));
        assert!(valid_name(&"a".repeat(64)));
    }
}
