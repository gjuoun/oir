//! Full-width ANSI background block for a submitted interactive user message.
//! Distinct from the neutral grey tool block: dark blue background, one blank
//! colored padding line above and below, one space left/right padding.

/// Dark blue background (256-color 24); tool blocks use grey 236.
const USER_BG: &str = "\x1b[48;5;24m";
const RESET: &str = "\x1b[0m";

/// Display width of one character: CJK/full-width/emoji take two columns.
fn char_width(c: char) -> usize {
    match u32::from(c) {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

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
mod tests {
    use super::*;

    fn strip_ansi(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn block_has_padding_rows_and_full_width_lines() {
        let out = user_block("hello", 20, true, false);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "top + content + bottom: {out:?}");
        for line in &lines {
            assert!(line.starts_with(USER_BG), "{line:?}");
            assert!(line.ends_with(RESET), "{line:?}");
            let plain = strip_ansi(line);
            assert_eq!(display_width(&plain), 20, "{line:?}");
        }
        assert!(strip_ansi(lines[0]).chars().all(|c| c == ' '));
        assert!(strip_ansi(lines[2]).chars().all(|c| c == ' '));
        let content = strip_ansi(lines[1]);
        assert_eq!(content.trim(), "hello");
        assert!(content.starts_with(' ') && content.ends_with(' '));
    }

    #[test]
    fn multiline_text_keeps_newlines_and_wraps_to_columns_minus_two() {
        let out = user_block("ab\ncd", 20, true, false);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "top + 2 content + bottom: {out:?}");
        let texts: Vec<String> = lines[1..3]
            .iter()
            .map(|l| strip_ansi(l).trim().to_owned())
            .collect();
        assert_eq!(texts, vec!["ab", "cd"]);
        let wrapped = user_block("hello world", 10, true, false);
        let rows: Vec<String> = wrapped
            .lines()
            .skip(1)
            .take(wrapped.lines().count() - 2)
            .map(|l| strip_ansi(l).trim().to_owned())
            .collect();
        assert_eq!(rows, vec!["hello wo", "rld"]);
        for line in wrapped.lines() {
            assert_eq!(display_width(&strip_ansi(line)), 10, "{line:?}");
        }
    }

    #[test]
    fn cjk_width_counts_two_and_never_splits_a_char() {
        let out = user_block("中中中文字", 8, true, false);
        let lines: Vec<&str> = out.lines().collect();
        let texts: Vec<String> = lines[1..lines.len() - 1]
            .iter()
            .map(|l| strip_ansi(l).trim().to_owned())
            .collect();
        assert_eq!(texts, vec!["中中中", "文字"]);
        for line in &lines {
            assert_eq!(display_width(&strip_ansi(line)), 8, "{line:?}");
        }
    }

    #[test]
    fn ansi_off_returns_empty_and_blank_before_adds_plain_line() {
        assert_eq!(user_block("hi", 80, false, true), "");
        let out = user_block("hi", 12, true, true);
        assert!(out.starts_with("\n\x1b[48;5;24m"), "{out:?}");
        assert_ne!(USER_BG, "\x1b[48;5;236m", "blue differs from tool grey");
    }
}
