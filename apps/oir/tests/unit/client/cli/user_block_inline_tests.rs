use super::super::tests::strip_ansi;
use super::*;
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
    let __c1 = lines[1..3].iter().map(|l| strip_ansi(l).trim().to_owned());
    let texts: Vec<String> = __c1.collect();
    assert_eq!(texts, vec!["ab", "cd"]);
    let wrapped = user_block("hello world", 10, true, false);
    let __g0 = wrapped.lines().skip(1).take(wrapped.lines().count() - 2);
    let rows: Vec<String> = __g0.map(|l| strip_ansi(l).trim().to_owned()).collect();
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
