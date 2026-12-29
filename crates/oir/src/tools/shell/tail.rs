//! Output-tail helpers for background shell jobs: last-N-lines
//! extraction, char-boundary clipping, and completed-job takeover.

use super::jobs::{CompletedJob, first_line, registry};

pub(super) fn tail_lines(text: &str, lines: usize) -> String {
    if lines == 0 {
        return String::new();
    }
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

pub(super) fn clip_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Completed-job output tail: last 50 lines, at most 6,000 chars.
pub(super) fn completed_tail(text: &str) -> String {
    let tail = tail_lines(text, 50);
    clip_chars(&tail, 6_000).to_owned()
}

pub fn take_completed(owner: Option<&str>) -> Vec<CompletedJob> {
    let mut reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut done = Vec::new();
    for job in &mut reg.jobs {
        if job.notified || !job.notify || !job.status.is_finished() {
            continue;
        }
        let belongs = match owner {
            Some(want) => job.owner.as_deref() == Some(want),
            None => job.owner.is_none(),
        };
        if !belongs {
            continue;
        }
        job.notified = true;
        let text_bytes = job
            .output
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .text();
        let text = String::from_utf8_lossy(&text_bytes).into_owned();
        done.push(CompletedJob {
            id: job.id.clone(),
            command: first_line(&job.command).to_string(),
            exit_code: job.status.exit_code(),
            status_label: job.status.label(),
            tail: completed_tail(&text),
        });
    }
    let taken_ids: Vec<String> = done.iter().map(|d| d.id.clone()).collect();
    // B1: account while still holding the shell lock (shell -> jobs), so
    // it cannot race ahead of the pending-wake note in
    // `record_finished` (which settles under the same shell lock).
    for id in &taken_ids {
        crate::kernel::jobs::note_wake_taken(id);
    }
    drop(reg);
    done
}

#[cfg(test)]
mod tests {
    use super::{clip_chars, tail_lines};

    #[test]
    fn tail_lines_cases() {
        assert_eq!(tail_lines("a\nb", 50), "a\nb");
        assert_eq!(tail_lines("a\nb\nc", 3), "a\nb\nc");
        assert_eq!(tail_lines("a\nb\nc", 2), "b\nc");
        assert_eq!(tail_lines("a\nb", 0), "");
        assert_eq!(tail_lines("", 5), "");
    }

    #[test]
    fn clip_chars_respects_boundaries() {
        assert_eq!(clip_chars("abc", 10), "abc");
        assert_eq!(clip_chars("abc", 2), "ab");
        // Multi-byte chars are never split: 3 chars of \u{哨}\u{兵}x clipped to 2.
        assert_eq!(clip_chars("哨兵x", 2).chars().count(), 2);
        let long = "x".repeat(7_000);
        assert_eq!(clip_chars(&long, 6_000).chars().count(), 6_000);
    }
}
