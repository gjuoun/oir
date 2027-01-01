//! Full-width ANSI background block for a submitted interactive user message.
//! Distinct from the neutral grey tool block: dark blue background, one blank
//! colored padding line above and below, one space left/right padding.

/// Dark blue background (256-color 24); tool blocks use grey 236.
const USER_BG: &str = "\x1b[48;5;24m";
const RESET: &str = "\x1b[0m";

use super::wrap::char_width;

fn display_width(line: &str) -> usize {
    line.chars().map(char_width).sum()
}

/// Wraps one logical line into chunks of at most \`width\` display columns.
/// Nothing is dropped; a wide char wider than \`width\` goes on its own row.
fn wrap_display(line: &str, width: usize) -> Vec<String> {
    if line.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut used = 0usize;
    for ch in line.chars() {
        let cw = char_width(ch);
        if used + cw > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            used = 0;
        }
        cur.push(ch);
        used += cw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn push_pad(out: &mut String, width: usize) {
    out.push_str(USER_BG);
    for _ in 0..width {
        out.push(' ');
    }
    out.push_str(RESET);
    out.push('\n');
}

/// Renders the user-message block (ANSI); empty when \`ansi\` is off so
/// piped/test output stays unchanged. \`blank_before\` emits one plain blank
/// line ahead of the block when a previous turn already produced output.
pub(crate) fn user_block(text: &str, columns: usize, ansi: bool, blank_before: bool) -> String {
    if !ansi {
        return String::new();
    }
    let width = columns.max(1);
    let content_width = width.saturating_sub(2).max(1);
    let mut out = String::new();
    if blank_before {
        out.push('\n');
    }
    push_pad(&mut out, width);
    for logical in text.split('\n') {
        for chunk in wrap_display(logical, content_width) {
            let w = display_width(&chunk);
            let fill = width.saturating_sub(2 + w);
            out.push_str(USER_BG);
            out.push(' ');
            out.push_str(&chunk);
            for _ in 0..fill {
                out.push(' ');
            }
            out.push(' ');
            out.push_str(RESET);
            out.push('\n');
        }
    }
    push_pad(&mut out, width);
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/client/cli/user_block_inline_tests.rs"]
mod tests;
