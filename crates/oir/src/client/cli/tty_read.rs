//! Raw-mode IO glue for the interactive line editor. No unsafe code:
//! raw mode is entered and restored by invoking `stty` (saving with
//! `-g`) from safe Rust. When setup fails, the caller falls back to
//! the cooked read_line path. Rendering goes through the wrap-aware
//! layout in tty_layout.rs, so long lines that wrap on the terminal
//! still redraw and backspace across the wrap boundary correctly.
use std::io::{Read, Write};
use std::process::{Command, Stdio};

use super::line_edit::{Feed, LineEditor};
use super::tty_layout::{display_text, move_below_block, render, terminal_columns};

/// Hint printed on the first Ctrl-C at an empty prompt.
const EXIT_HINT: &str = "Press Ctrl-C again to exit";

/// What one submitted editor session produced.
pub(super) enum ReadOutcome {
    Line(String),
    Cancelled,
    Eof,
}

/// Saved terminal state, restored on drop (or explicitly before return).
struct RawGuard {
    saved: Option<String>,
    seqs: bool,
}

impl RawGuard {
    fn enable(out: &mut impl Write) -> Option<Self> {
        let saved = stty_capture("-g")?;
        let mut guard = RawGuard {
            saved: Some(saved),
            seqs: false,
        };
        if !stty_apply(&[
            "-echo", "-icanon", "-isig", "-opost", "-icrnl", "min", "1", "time", "0",
        ]) {
            guard.restore(out);
            return None;
        }
        let _ = out.write_all(b"\x1b[>1u\x1b[?2004h");
        let _ = out.flush();
        guard.seqs = true;
        Some(guard)
    }

    fn restore(&mut self, out: &mut impl Write) {
        if self.seqs {
            let _ = out.write_all(b"\x1b[<u\x1b[?2004l");
            let _ = out.flush();
            self.seqs = false;
        }
        if let Some(saved) = self.saved.take() {
            let _ = Command::new("stty")
                .arg(saved)
                .stdin(Stdio::inherit())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let mut out = std::io::stdout().lock();
        self.restore(&mut out);
    }
}

fn stty_capture(arg: &str) -> Option<String> {
    let out = Command::new("stty")
        .arg(arg)
        .stdin(Stdio::inherit())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn stty_apply(args: &[&str]) -> bool {
    Command::new("stty")
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn write_exit_hint(out: &mut impl Write) {
    let _ = write!(out, "\r\n{EXIT_HINT}\r\n");
}

/// Erases the prompt block (all rendered lines above the cursor row) ready
/// for the caller to draw the submitted user-message block in its place.
fn erase_prompt(out: &mut impl Write, last_row: usize) {
    let _ = write!(out, "\r");
    if last_row > 0 {
        let _ = write!(out, "\u{1b}[{last_row}A");
    }
    let _ = write!(out, "\u{1b}[J");
}

/// Reads one line in raw mode. `None` when raw setup fails (caller falls
/// back to the cooked path). The terminal is always restored before this
/// returns, and `history` is updated with the submitted line. When `ansi`
/// is on, a submitted prompt block is erased instead of left in scrollback.
fn read_line_raw<W: Write>(
    prompt: &str,
    history: &mut Vec<String>,
    ansi: bool,
    hidden: bool,
    single_line: bool,
    out: &mut W,
) -> Option<ReadOutcome> {
    let mut guard = RawGuard::enable(out)?;
    let columns = terminal_columns();
    let mut editor = LineEditor::new(std::mem::take(history));
    editor.set_single_line(single_line);
    let mut input = std::io::stdin().lock().bytes();
    let mut last_row = 0usize;
    render(out, prompt, &editor, &mut last_row, columns, hidden);
    let outcome = loop {
        match input.next() {
            None | Some(Err(_)) => break ReadOutcome::Eof,
            Some(Ok(byte)) => match editor.feed_byte(byte) {
                Feed::Continue | Feed::Cleared => {
                    render(out, prompt, &editor, &mut last_row, columns, hidden);
                }
                Feed::Armed => {
                    write_exit_hint(out);
                    last_row = 0;
                    render(out, prompt, &editor, &mut last_row, columns, hidden);
                }
                Feed::Submit => break ReadOutcome::Line(editor.text()),
                Feed::Cancelled => break ReadOutcome::Cancelled,
                Feed::Eof => break ReadOutcome::Eof,
            },
        }
    };
    if ansi && matches!(&outcome, ReadOutcome::Line(_)) {
        erase_prompt(out, last_row);
    } else {
        let (text, cursor) = display_text(&editor, hidden);
        move_below_block(out, prompt, &text, cursor, columns, last_row);
    }
    let _ = out.flush();
    guard.restore(out);
    *history = editor.into_history();
    Some(outcome)
}

/// Interactive-loop read: multiline editor on stdout, with history.
pub(super) fn read_line_tty(
    prompt: &str,
    history: &mut Vec<String>,
    ansi: bool,
) -> Option<ReadOutcome> {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    read_line_raw(prompt, history, ansi, false, false, &mut out)
}

/// Setup-prompt read: single-line editor on stderr (the setup stream),
/// hidden input never echoed. Returns `None` when raw setup fails so
/// the caller can fall back to the cooked path.
pub(super) fn read_setup_line(prompt: &str, hidden: bool) -> Option<ReadOutcome> {
    let stderr = std::io::stderr();
    let mut out = stderr.lock();
    read_line_raw(prompt, &mut Vec::new(), false, hidden, true, &mut out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_str(
        editor: &LineEditor,
        last_row: &mut usize,
        columns: usize,
        hidden: bool,
    ) -> String {
        let mut out = Vec::new();
        render(&mut out, "P: ", editor, last_row, columns, hidden);
        String::from_utf8(out).unwrap_or_default()
    }

    #[test]
    fn render_multiline_uses_continuation_prefix_and_cursor() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"ab\ncd" {
            editor.feed_byte(*b);
        }
        let mut last_row = 0;
        let s = render_str(&editor, &mut last_row, 80, false);
        assert!(s.contains("P: ab\r\n  cd"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[4C"), "{s:?}");
        assert_eq!(last_row, 1);
        editor.feed_byte(0x01);
        let s = render_str(&editor, &mut last_row, 80, false);
        assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[3C"), "{s:?}");
        assert_eq!(last_row, 0);
    }

    #[test]
    fn backspace_across_wrap_boundary_unsticks_cursor() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"abcdefghij" {
            editor.feed_byte(*b);
        }
        let mut last_row = 0;
        let s = render_str(&editor, &mut last_row, 10, false);
        assert!(s.contains("P: abcdefg\r\nhij"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[3C"), "{s:?}");
        assert_eq!(last_row, 1);
        for _ in 0..3 {
            editor.feed_byte(0x7f);
        }
        assert_eq!(editor.text(), "abcdefg");
        let s = render_str(&editor, &mut last_row, 10, false);
        assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
        assert!(s.ends_with("\r\n\r"), "{s:?}");
        assert_eq!(last_row, 1, "cursor on phantom row past full row");
        editor.feed_byte(0x7f);
        let s = render_str(&editor, &mut last_row, 10, false);
        assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[9C"), "{s:?}");
        assert_eq!(last_row, 0);
    }

    #[test]
    fn render_hidden_never_echoes_text() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"secret" {
            editor.feed_byte(*b);
        }
        let mut last_row = 0;
        let s = render_str(&editor, &mut last_row, 80, true);
        assert_eq!(s, "\r\u{1b}[JP: \r\u{1b}[3C", "{s:?}");
        assert_eq!(last_row, 0);
    }

    #[test]
    fn render_clears_stale_lines_after_ctrl_c() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"x\ny" {
            editor.feed_byte(*b);
        }
        let mut last_row = 0;
        let _ = render_str(&editor, &mut last_row, 80, false);
        assert_eq!(last_row, 1);
        assert_eq!(editor.feed_byte(0x03), Feed::Cleared);
        let s = render_str(&editor, &mut last_row, 80, false);
        assert!(s.contains("P: "), "{s:?}");
        assert!(!s.contains("\r\n"), "no continuation line left: {s:?}");
        assert_eq!(last_row, 0);
    }

    #[test]
    fn erase_prompt_moves_up_and_clears_block() {
        let mut out = Vec::new();
        erase_prompt(&mut out, 0);
        assert_eq!(String::from_utf8(out).unwrap_or_default(), "\r\u{1b}[J");
        let mut out = Vec::new();
        erase_prompt(&mut out, 2);
        assert_eq!(
            String::from_utf8(out).unwrap_or_default(),
            "\r\u{1b}[2A\u{1b}[J"
        );
    }

    #[test]
    fn exit_hint_names_the_second_ctrl_c() {
        let mut out = Vec::new();
        write_exit_hint(&mut out);
        let s = String::from_utf8(out).unwrap_or_default();
        assert!(s.contains("Press Ctrl-C again to exit"), "{s:?}");
    }
}
