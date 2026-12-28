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

#[test]
fn insert_cursor_and_delete_keys() {
    let mut ed = typed("ac");
    feed(&mut ed, b"\x1b[D");
    feed(&mut ed, b"b");
    assert_eq!(ed.text(), "abc");
    assert_eq!(ed.cursor(), 2);
    feed(&mut ed, &[0x7f]);
    assert_eq!(ed.text(), "ac");
    feed(&mut ed, b"\x1b[3~");
    assert_eq!(ed.text(), "a");
    feed(&mut ed, b"\x1b[H");
    feed(&mut ed, b"\x1b[F");
    assert_eq!(ed.cursor(), 1);
    feed(&mut ed, b"\x1bOD");
    assert_eq!(ed.cursor(), 0);
}

#[test]
fn alt_and_ctrl_arrows_jump_words() {
    let mut ed = typed("foo  bar_baz qux");
    feed(&mut ed, b"\x1b[1;3D");
    assert_eq!(ed.cursor(), 13, "alt-left to start of qux");
    feed(&mut ed, b"\x1b[1;3D");
    assert_eq!(ed.cursor(), 5, "alt-left to start of bar_baz");
    feed(&mut ed, b"\x1b[1;5C");
    assert_eq!(ed.cursor(), 12, "ctrl-right to end of bar_baz");
    feed(&mut ed, b"\x1bb");
    assert_eq!(ed.cursor(), 5, "esc-b word left");
    feed(&mut ed, b"\x1bf");
    assert_eq!(ed.cursor(), 12, "esc-f word right");
    feed(&mut ed, b"\x1b[H");
    feed(&mut ed, b"\x1b[1;5C");
    assert_eq!(ed.cursor(), 3, "ctrl-right to end of foo");
}

#[test]
fn kill_keys_line_and_word() {
    let mut ed = typed("hello world");
    feed(&mut ed, b"\x1b[1;3D");
    assert_eq!(ed.cursor(), 6);
    feed(&mut ed, &[0x0b]);
    assert_eq!(ed.text(), "hello ");
    let mut ed = typed("foo bar");
    feed(&mut ed, &[0x17]);
    assert_eq!(ed.text(), "foo ", "ctrl-w deletes word left");
    feed(&mut ed, b"\x1b\x7f");
    assert_eq!(ed.text(), "", "alt-backspace deletes word left");
    let mut ed = typed("foo bar");
    feed(&mut ed, b"\x1b[H");
    feed(&mut ed, b"\x1bd");
    assert_eq!(ed.text(), " bar", "alt-d deletes word right");
    let mut ed = typed("whole line");
    feed(&mut ed, &[0x15]);
    assert_eq!(ed.text(), "", "ctrl-u deletes to start");
    let mut ed = typed("foo bar");
    feed(&mut ed, b"\x1b[H");
    feed(&mut ed, b"\x1b[3;5~");
    assert_eq!(ed.text(), " bar", "ctrl-delete kills word right");
}

#[test]
fn home_end_ctrl_a_e() {
    let mut ed = typed("abc");
    feed(&mut ed, &[0x01]);
    assert_eq!(ed.cursor(), 0);
    feed(&mut ed, &[0x05]);
    assert_eq!(ed.cursor(), 3);
}

#[test]
fn history_up_down_with_stash() {
    let mut ed = LineEditor::new(vec!["one".to_owned(), "two".to_owned()]);
    feed(&mut ed, b"par");
    feed(&mut ed, b"\x1b[A");
    assert_eq!(ed.text(), "two");
    feed(&mut ed, b"\x1b[A");
    assert_eq!(ed.text(), "one");
    feed(&mut ed, b"\x1b[A");
    assert_eq!(ed.text(), "one", "stays at oldest");
    feed(&mut ed, b"\x1b[B");
    assert_eq!(ed.text(), "two");
    feed(&mut ed, b"\x1b[B");
    assert_eq!(ed.text(), "par", "down past newest restores stash");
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
    assert_eq!(ed.text(), "", "ctrl-c clears the buffer");
    assert_eq!(ed.cursor(), 0);
    assert_eq!(feed(&mut ed, &[0x03]), Feed::Armed);
    feed(&mut ed, b"x");
    assert_eq!(ed.text(), "x");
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
    feed(&mut ed, &[0x04]);
    assert_eq!(ed.text(), "b", "ctrl-d mid-line deletes a char");
    feed(&mut ed, b"\x1b[100;5u");
    assert_eq!(ed.text(), "", "kitty ctrl-d deletes a char mid-line");
}

#[test]
fn ctrl_j_and_shift_enter_insert_newline() {
    let mut ed = typed("one");
    assert_eq!(feed(&mut ed, b"\n"), Feed::Continue, "ctrl-j keeps editing");
    assert_eq!(ed.text(), "one\n");
    assert_eq!(ed.cursor(), 4);
    feed(&mut ed, b"two");
    assert_eq!(feed(&mut ed, b"\x1b[13;2u"), Feed::Continue, "shift-enter");
    assert_eq!(ed.text(), "one\ntwo\n");
    feed(&mut ed, b"three");
    assert_eq!(feed(&mut ed, b"\x1b[13u"), Feed::Submit, "enter submits");
    let hist = ed.into_history();
    assert_eq!(hist, vec!["one\ntwo\nthree".to_owned()]);
}

#[test]
fn bracketed_paste_keeps_newlines_without_submit() {
    let mut ed = LineEditor::new(Vec::new());
    assert_eq!(
        feed(&mut ed, b"\x1b[200~line1\nline2\r\nline3\x1b[201~"),
        Feed::Continue
    );
    assert_eq!(ed.text(), "line1\nline2\nline3");
    assert_eq!(ed.cursor(), 17);
    feed(&mut ed, b"!");
    assert_eq!(ed.text(), "line1\nline2\nline3!");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    assert_eq!(ed.into_history(), vec!["line1\nline2\nline3!".to_owned()]);
}

#[test]
fn multiline_cursor_moves_across_lines_and_history() {
    let mut ed = typed("ab\ncd");
    assert_eq!(ed.cursor(), 5);
    feed(&mut ed, b"\x1b[D");
    feed(&mut ed, b"\x1b[D");
    assert_eq!(ed.cursor(), 3, "left moves on the second line");
    feed(&mut ed, b"\x1b[D");
    assert_eq!(ed.cursor(), 2, "left crosses the newline");
    feed(&mut ed, b"\x1b[C");
    assert_eq!(ed.cursor(), 3);
    feed(&mut ed, &[0x7f]);
    assert_eq!(ed.text(), "abcd", "backspace joins lines");
    let mut ed = typed("one\ntwo");
    assert_eq!(feed(&mut ed, b"\r"), Feed::Submit);
    let mut ed = LineEditor::new(ed.into_history());
    feed(&mut ed, b"\x1b[A");
    assert_eq!(
        ed.text(),
        "one\ntwo",
        "history stores whole multiline entry"
    );
    assert_eq!(ed.cursor(), 7);
}

#[test]
fn kitty_control_letters_and_backspace() {
    let mut ed = typed("foo bar");
    feed(&mut ed, b"\x1b[97;5u");
    assert_eq!(ed.cursor(), 0, "ctrl-a");
    feed(&mut ed, b"\x1b[101;5u");
    assert_eq!(ed.cursor(), 7, "ctrl-e");
    feed(&mut ed, b"\x1b[119;5u");
    assert_eq!(ed.text(), "foo ", "ctrl-w");
    feed(&mut ed, b"\x1b[107;5u");
    assert_eq!(ed.text(), "foo ", "ctrl-k at end is a no-op");
    feed(&mut ed, b"\x1b[97;5u");
    feed(&mut ed, b"\x1b[107;5u");
    assert_eq!(ed.text(), "", "ctrl-k kills right");
    let mut ed = typed("abc");
    feed(&mut ed, b"\x1b[117;5u");
    assert_eq!(ed.text(), "", "ctrl-u kills left");
    let mut ed = typed("ab");
    feed(&mut ed, b"\x1b[127u");
    assert_eq!(ed.text(), "a", "kitty backspace");
    feed(&mut ed, b"\x1b[999;5u");
    assert_eq!(ed.text(), "a", "unknown csi-u ignored");
}

#[test]
fn single_line_enter_submits_and_backspace_edits_long_line() {
    let mut ed = LineEditor::new(Vec::new());
    ed.set_single_line(true);
    feed(&mut ed, b"https://example.test/a/very/long/path");
    feed(&mut ed, &[0x7f, 0x7f]);
    assert_eq!(ed.text(), "https://example.test/a/very/long/pa");
    assert_eq!(
        feed(&mut ed, b"\n"),
        Feed::Submit,
        "LF submits in single-line"
    );
    let mut ed = LineEditor::new(Vec::new());
    ed.set_single_line(true);
    feed(&mut ed, b"ab");
    assert_eq!(
        feed(&mut ed, b"\x1b[106;5u"),
        Feed::Submit,
        "ctrl-j submits"
    );
    let mut ed = LineEditor::new(Vec::new());
    ed.set_single_line(true);
    feed(&mut ed, b"\x1b[200~a\r\nb\x1b[201~");
    assert_eq!(ed.text(), "ab", "pasted newlines dropped");
}

#[test]
fn unknown_sequences_ignored_and_utf8_typed() {
    let mut ed = LineEditor::new(Vec::new());
    feed(&mut ed, b"\x1b[9;9z");
    feed(&mut ed, "hé›x".as_bytes());
    assert_eq!(ed.text(), "hé›x");
    assert_eq!(ed.cursor(), 4);
}
