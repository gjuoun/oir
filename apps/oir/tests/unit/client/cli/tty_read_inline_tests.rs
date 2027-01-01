use super::*;
fn typed(bytes: &[u8]) -> LineEditor {
    let mut editor = LineEditor::new(Vec::new());
    for b in bytes {
        editor.feed_byte(*b);
    }
    editor
}
fn render_str(editor: &LineEditor, last_row: &mut usize, columns: usize) -> String {
    let mut out = Vec::new();
    render(&mut out, "P: ", editor, last_row, columns);
    String::from_utf8(out).unwrap_or_default()
}
#[test]
fn render_multiline_uses_continuation_prefix_and_cursor() {
    let mut editor = typed(b"ab\ncd");
    let mut last_row = 0;
    let s = render_str(&editor, &mut last_row, 80);
    assert!(s.contains("P: ab\r\n  cd"), "{s:?}");
    assert!(s.ends_with("\r\u{1b}[4C"), "{s:?}");
    assert_eq!(last_row, 1);
    editor.feed_byte(0x01);
    let s = render_str(&editor, &mut last_row, 80);
    assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
    assert!(s.ends_with("\r\u{1b}[3C"), "{s:?}");
    assert_eq!(last_row, 0);
}
#[test]
fn backspace_across_wrap_boundary_unsticks_cursor() {
    let mut editor = typed(b"abcdefghij");
    let mut last_row = 0;
    let s = render_str(&editor, &mut last_row, 10);
    assert!(s.contains("P: abcdefg\r\nhij"), "{s:?}");
    assert!(s.ends_with("\r\u{1b}[3C"), "{s:?}");
    assert_eq!(last_row, 1);
    for _ in 0..3 {
        editor.feed_byte(0x7f);
    }
    assert_eq!(editor.text(), "abcdefg");
    let s = render_str(&editor, &mut last_row, 10);
    assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
    assert!(s.ends_with("\r\n\r"), "{s:?}");
    assert_eq!(last_row, 1, "cursor on phantom row past full row");
    editor.feed_byte(0x7f);
    let s = render_str(&editor, &mut last_row, 10);
    assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
    assert!(s.ends_with("\r\u{1b}[9C"), "{s:?}");
    assert_eq!(last_row, 0);
}
#[test]
fn render_clears_stale_lines_after_ctrl_c() {
    let mut editor = typed(b"x\ny");
    let mut last_row = 0;
    let _ = render_str(&editor, &mut last_row, 80);
    assert_eq!(last_row, 1);
    assert_eq!(editor.feed_byte(0x03), Feed::Cleared);
    let s = render_str(&editor, &mut last_row, 80);
    assert!(s.contains("P: "), "{s:?}");
    assert!(!s.contains("\r\n"), "no continuation line left: {s:?}");
    assert_eq!(last_row, 0);
}
#[test]
fn erase_prompt_moves_up_and_clears_block() {
    // (rows cleared, expected output)
    for (case, rows, want) in [
        ("zero-rows", 0, "\r\u{1b}[J"),
        ("two-rows", 2, "\r\u{1b}[2A\u{1b}[J"),
    ] {
        let mut out = Vec::new();
        erase_prompt(&mut out, rows);
        assert_eq!(String::from_utf8(out).unwrap_or_default(), want, "{case}");
    }
}
#[test]
fn exit_hint_names_the_second_ctrl_c() {
    let mut out = Vec::new();
    write_exit_hint(&mut out);
    let s = String::from_utf8(out).unwrap_or_default();
    assert!(s.contains("Press Ctrl-C again to exit"), "{s:?}");
}
