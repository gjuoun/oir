//! Window math for `read`, copied from agent-engine `read.tool.ts`
//! (`normalizeWindow`, `toNumberedWindow`, `formatSuccess`,
//! `responseTruncationMarker`).

use crate::tools::MAX_OUTPUT;

/// A line longer than this many chars is cut and marked (agent-engine
/// `MAX_LINE_LENGTH`).
pub(crate) const MAX_LINE_LENGTH: usize = 2000;

pub(crate) const LINE_TRUNCATION_SUFFIX: &str = "... (line truncated)";

/// agent-engine caps the numbered window at `MAX_RESPONSE_CHARS = 50_000`.
/// oir keeps `MAX_OUTPUT - 1024` (1 KiB headroom for the anchor line and the
/// truncation marker) so a read result never crosses the spill threshold.
pub(crate) const MAX_RESPONSE_CHARS: usize = MAX_OUTPUT - 1024;

/// Resolve `start_line`/`end_line` (1-based): default start 1, an inverted
/// window is swapped, `None` end reads to EOF.
pub(crate) fn normalize(start_line: Option<i64>, end_line: Option<i64>) -> (usize, Option<usize>) {
    let start = start_line.unwrap_or(1).max(1);
    let end = end_line.map(|end| end.max(1));
    let (start, end) = match end {
        Some(end) if end < start => (end, Some(start)),
        Some(end) => (start, Some(end)),
        None => (start, None),
    };
    (to_usize(start), end.map(to_usize))
}

fn to_usize(n: i64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The inclusive last line of the window, clamped to the file's line count.
pub(crate) fn clamp(end_line: Option<usize>, total_lines: usize) -> usize {
    end_line.map_or(total_lines, |end| end.min(total_lines))
}

/// Digit width of the last line number in the window.
pub(crate) fn width(last_line_no: usize) -> usize {
    last_line_no.max(1).to_string().len()
}

/// Cut a line longer than [`MAX_LINE_LENGTH`] chars and mark it.
pub(crate) fn truncate_line(line: &str) -> String {
    if line.chars().count() <= MAX_LINE_LENGTH {
        return line.to_string();
    }
    let head: String = line.chars().take(MAX_LINE_LENGTH).collect();
    format!("{head}{LINE_TRUNCATION_SUFFIX}")
}

/// Right-aligned line number, `:`, then the line text.
pub(crate) fn render_line(line_no: usize, text: &str, width: usize) -> String {
    format!("{line_no:>width$}:{text}")
}

/// `<display>#L<a>-<b>[ of <total>]` + newline + numbered content; a == b
/// writes `#L<a>`.
pub(crate) fn format_success(
    display: &str,
    start_line: usize,
    end_line: usize,
    content: &str,
    total_lines: usize,
) -> String {
    let anchor = if start_line == end_line {
        format!("#L{start_line}")
    } else {
        format!("#L{start_line}-{end_line}")
    };
    let totals = if end_line < total_lines {
        format!(" of {total_lines}")
    } else {
        String::new()
    };
    format!("{display}{anchor}{totals}\n{content}")
}

/// Verbatim agent-engine response-truncation marker (em dash included).
pub(crate) fn response_truncation_marker(at: usize, of: usize) -> String {
    format!("... [response truncated at line {at} of {of} — narrow start_line/end_line]")
}

#[cfg(test)]
#[path = "../../../tests/unit/tools/files/read_window_inline_tests.rs"]
mod tests;
