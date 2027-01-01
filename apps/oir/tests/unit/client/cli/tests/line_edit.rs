use super::super::line_edit::{Feed, LineEditor};
fn feed(ed: &mut LineEditor, bytes: &[u8]) -> Feed {
    let mut last = Feed::Continue;
    for byte in bytes {
        last = ed.feed_byte(*byte);
    }
    last
}
fn typed(text: &str) -> LineEditor {
    let mut ed = LineEditor::new(Vec::new());
    feed(&mut ed, text.as_bytes());
    ed
}
/// Feed bytes, then assert the resulting text and cursor.
fn step(ed: &mut LineEditor, bytes: &[u8], text: &str, cursor: usize) {
    feed(ed, bytes);
    assert_eq!(ed.text(), text);
    assert_eq!(ed.cursor(), cursor);
}
fn text_after(ed: &mut LineEditor, bytes: &[u8], text: &str) {
    feed(ed, bytes);
    assert_eq!(ed.text(), text);
}
fn cursor_after(ed: &mut LineEditor, bytes: &[u8], cursor: usize) {
    feed(ed, bytes);
    assert_eq!(ed.cursor(), cursor);
}
#[test]
fn insert_cursor_and_delete_keys() {
    let mut ed = typed("ac");
    step(&mut ed, b"\x1b[D", "ac", 1);
    step(&mut ed, b"b", "abc", 2);
    text_after(&mut ed, &[0x7f], "ac");
    text_after(&mut ed, b"\x1b[3~", "a");
    feed(&mut ed, b"\x1b[H");
    cursor_after(&mut ed, b"\x1b[F", 1);
    cursor_after(&mut ed, b"\x1bOD", 0);
    // home_end_ctrl_a_e
    let mut ed = typed("abc");
    cursor_after(&mut ed, &[0x01], 0);
    cursor_after(&mut ed, &[0x05], 3);
}
#[test]
fn alt_and_ctrl_arrows_jump_words() {
    // (bytes, expected cursor, case note)
    let mut ed = typed("foo  bar_baz qux");
    cursor_after(&mut ed, b"\x1b[1;3D", 13);
    cursor_after(&mut ed, b"\x1b[1;3D", 5);
    cursor_after(&mut ed, b"\x1b[1;5C", 12);
    cursor_after(&mut ed, b"\x1bb", 5);
    cursor_after(&mut ed, b"\x1bf", 12);
    feed(&mut ed, b"\x1b[H");
    cursor_after(&mut ed, b"\x1b[1;5C", 3);
}
#[test]
fn kill_keys_line_and_word() {
    let mut ed = typed("hello world");
    cursor_after(&mut ed, b"\x1b[1;3D", 6);
    text_after(&mut ed, &[0x0b], "hello ");
    let mut ed = typed("foo bar");
    text_after(&mut ed, &[0x17], "foo ");
    text_after(&mut ed, b"\x1b\x7f", "");
    let mut ed = typed("foo bar");
    feed(&mut ed, b"\x1b[H");
    text_after(&mut ed, b"\x1bd", " bar");
    let mut ed = typed("whole line");
    text_after(&mut ed, &[0x15], "");
    let mut ed = typed("foo bar");
    feed(&mut ed, b"\x1b[H");
    text_after(&mut ed, b"\x1b[3;5~", " bar");
}
#[test]
fn history_up_down_with_stash() {
    let mut ed = LineEditor::new(vec!["one".to_owned(), "two".to_owned()]);
    feed(&mut ed, b"par");
    for (bytes, want) in [
        (&b"\x1b[A"[..], "two"),
        (&b"\x1b[A"[..], "one"),
        (&b"\x1b[A"[..], "one"),
        (&b"\x1b[B"[..], "two"),
        (&b"\x1b[B"[..], "par"),
    ] {
        text_after(&mut ed, bytes, want);
    }
}
#[test]
fn submit_records_history_without_duplicates() {
    let mut ed = typed("one");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    let mut hist = ed.into_history();
    assert_eq!(hist, vec!["one".to_owned()]);
    let mut ed = LineEditor::new(std::mem::take(&mut hist));
    feed(&mut ed, b"one");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    assert_eq!(ed.into_history(), vec!["one".to_owned()], "no duplicate");
    let mut ed = typed("");
    feed(&mut ed, b"\r");
    assert!(ed.into_history().is_empty(), "empty line not recorded");
}
#[test]
fn ctrl_c_three_states() {
    let mut ed = typed("draft\nlines");
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Cleared);
    step(&mut ed, b"", "", 0);
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Armed);
    text_after(&mut ed, b"x", "x");
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Cleared);
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Armed);
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Cancelled);
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Armed, "armed resets on exit");
    // Kitty Ctrl+C (99;5u) follows the same state machine.
    assert_eq!(feed(&mut ed, b"\x1b[99;5u"), Feed::Cancelled);
    let mut ed = typed("abc");
    assert_eq!(feed(&mut ed, b"\x1b[99;5u"), Feed::Cleared);
    assert_eq!(ed.text(), "");
}
#[test]
fn ctrl_d_eof_and_delete() {
    let mut ed = typed("");
    assert_eq!(feed(&mut ed, &[0x04]), Feed::Eof);
    assert_eq!(feed(&mut ed, b"\x1b[100;5u"), Feed::Eof);
    let mut ed = typed("ab");
    feed(&mut ed, b"\x1b[H");
    text_after(&mut ed, &[0x04], "b");
    text_after(&mut ed, b"\x1b[100;5u", "");
}
#[test]
fn ctrl_j_and_shift_enter_insert_newline() {
    let mut ed = typed("one");
    assert_eq!(feed(&mut ed, b"\n"), Feed::Continue, "ctrl-j keeps editing");
    step(&mut ed, b"", "one\n", 4);
    feed(&mut ed, b"two");
    assert_eq!(feed(&mut ed, b"\x1b[13;2u"), Feed::Continue, "shift-enter");
    assert_eq!(ed.text(), "one\ntwo\n");
    feed(&mut ed, b"three");
    assert_eq!(feed(&mut ed, b"\x1b[13u"), Feed::Submit, "enter submits");
    assert_eq!(ed.into_history(), vec!["one\ntwo\nthree".to_owned()]);
}
#[test]
fn bracketed_paste_keeps_newlines_without_submit() {
    let mut ed = LineEditor::new(Vec::new());
    let __a = feed(&mut ed, b"\x1b[200~line1\nline2\r\nline3\x1b[201~");
    assert_eq!(__a, Feed::Continue);
    step(&mut ed, b"", "line1\nline2\nline3", 17);
    text_after(&mut ed, b"!", "line1\nline2\nline3!");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    assert_eq!(ed.into_history(), vec!["line1\nline2\nline3!".to_owned()]);
}
#[test]
fn multiline_cursor_moves_across_lines_and_history() {
    let mut ed = typed("ab\ncd");
    assert_eq!(ed.cursor(), 5);
    feed(&mut ed, b"\x1b[D");
    cursor_after(&mut ed, b"\x1b[D", 3);
    cursor_after(&mut ed, b"\x1b[D", 2);
    cursor_after(&mut ed, b"\x1b[C", 3);
    text_after(&mut ed, &[0x7f], "abcd");
    let mut ed = typed("one\ntwo");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    let mut ed = LineEditor::new(ed.into_history());
    step(&mut ed, b"\x1b[A", "one\ntwo", 7);
}
#[test]
fn kitty_control_letters_and_backspace() {
    let mut ed = typed("foo bar");
    cursor_after(&mut ed, b"\x1b[97;5u", 0);
    cursor_after(&mut ed, b"\x1b[101;5u", 7);
    text_after(&mut ed, b"\x1b[119;5u", "foo ");
    text_after(&mut ed, b"\x1b[107;5u", "foo ");
    feed(&mut ed, b"\x1b[97;5u");
    text_after(&mut ed, b"\x1b[107;5u", "");
    let mut ed = typed("abc");
    text_after(&mut ed, b"\x1b[117;5u", "");
    let mut ed = typed("ab");
    text_after(&mut ed, b"\x1b[127u", "a");
    text_after(&mut ed, b"\x1b[999;5u", "a");
}
#[test]
fn lf_inserts_newline_paste_keeps_newlines_and_backspace_edits_long_line() {
    let mut ed = LineEditor::new(Vec::new());
    feed(&mut ed, b"https://example.test/a/very/long/path");
    let __a0 = &mut ed;
    text_after(__a0, &[0x7f, 0x7f], "https://example.test/a/very/long/pa");
    assert_eq!(feed(&mut ed, b"\n"), Feed::Continue, "LF inserts a newline");
    assert_eq!(ed.text(), "https://example.test/a/very/long/pa\n");
    let mut ed = LineEditor::new(Vec::new());
    text_after(&mut ed, b"\x1b[200~a\r\nb\x1b[201~", "a\nb");
}
#[test]
fn unknown_sequences_ignored_and_utf8_typed() {
    let mut ed = LineEditor::new(Vec::new());
    feed(&mut ed, b"\x1b[9;9z");
    step(&mut ed, "hé›x".as_bytes(), "hé›x", 4);
}
