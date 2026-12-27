//! Raw-mode IO glue for the interactive line editor. No unsafe code:
//! raw mode is entered and restored by invoking \`stty\` (saving with
//! \`-g\`) from safe Rust. When setup fails, the caller falls back to
//! the cooked read_line path.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use super::line_edit::{Feed, LineEditor};

/// Prefix drawn before every buffer line after the first one.
const CONTINUATION: &str = "  ";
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
    fn enable() -> Option<Self> {
        let saved = stty_capture("-g")?;
        let mut guard = RawGuard {
            saved: Some(saved),
            seqs: false,
        };
        if !stty_apply(&[
            "-echo", "-icanon", "-isig", "-opost", "-icrnl", "min", "1", "time", "0",
        ]) {
            guard.restore();
            return None;
        }
        {
            let mut out = std::io::stdout();
            let _ = out.write_all(b"\x1b[>1u\x1b[?2004h");
            let _ = out.flush();
        }
        guard.seqs = true;
        Some(guard)
    }

    fn restore(&mut self) {
        if self.seqs {
            let mut out = std::io::stdout();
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
        self.restore();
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

/// Row/column of the editor cursor inside the rendered prompt block.
fn cursor_at(prompt: &str, text: &str, cursor: usize) -> (usize, usize) {
    let before: String = text.chars().take(cursor).collect();
    let row = before.matches('\n').count();
    let line_len = before.rsplit('\n').next().map_or(0, |s| s.chars().count());
    let offset = if row == 0 {
        prompt.chars().count()
    } else {
        CONTINUATION.len()
    };
    (row, offset + line_len)
}

fn render(out: &mut impl Write, prompt: &str, editor: &LineEditor, last_row: &mut usize) {
    if *last_row > 0 {
        let _ = write!(out, "\u{1b}[{}A", *last_row);
    }
    let _ = write!(out, "\r\u{1b}[J{prompt}");
    let text = editor.text();
    let mut rows = 1usize;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            let _ = write!(out, "\r\n{CONTINUATION}");
            rows += 1;
        }
        let _ = out.write_all(line.as_bytes());
    }
    let (row, col) = cursor_at(prompt, &text, editor.cursor());
    let up = rows - 1 - row;
    if up > 0 {
        let _ = write!(out, "\u{1b}[{up}A");
    }
    let _ = out.write_all(b"\r");
    if col > 0 {
        let _ = write!(out, "\u{1b}[{col}C");
    }
    let _ = out.flush();
    *last_row = row;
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

/// Reads one line in raw mode. \`None\` when raw setup fails (caller falls
/// back to the cooked path). The terminal is always restored before this
/// returns, and \`history\` is updated with the submitted line. When \`ansi\`
/// is on, a submitted prompt block is erased instead of left in scrollback.
pub(super) fn read_line_tty(
    prompt: &str,
    history: &mut Vec<String>,
    ansi: bool,
) -> Option<ReadOutcome> {
    let mut guard = RawGuard::enable()?;
    let mut editor = LineEditor::new(std::mem::take(history));
    let mut input = std::io::stdin().lock().bytes();
    let mut out = std::io::stdout().lock();
    let mut last_row = 0usize;
    render(&mut out, prompt, &editor, &mut last_row);
    let outcome = loop {
        match input.next() {
            None | Some(Err(_)) => break ReadOutcome::Eof,
            Some(Ok(byte)) => match editor.feed_byte(byte) {
                Feed::Continue | Feed::Cleared => {
                    render(&mut out, prompt, &editor, &mut last_row);
                }
                Feed::Armed => {
                    write_exit_hint(&mut out);
                    last_row = 0;
                    render(&mut out, prompt, &editor, &mut last_row);
                }
                Feed::Submit => break ReadOutcome::Line(editor.text()),
                Feed::Cancelled => break ReadOutcome::Cancelled,
                Feed::Eof => break ReadOutcome::Eof,
            },
        }
    };
    if ansi && matches!(&outcome, ReadOutcome::Line(_)) {
        erase_prompt(&mut out, last_row);
    } else {
        let rows = 1 + editor.text().matches('\n').count();
        let down = rows.saturating_sub(1 + last_row);
        if down > 0 {
            let _ = write!(out, "\u{1b}[{down}B");
        }
        let _ = write!(out, "\r\n");
    }
    let _ = out.flush();
    drop(out);
    guard.restore();
    *history = editor.into_history();
    Some(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_multiline_uses_continuation_prefix_and_cursor() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"ab\ncd" {
            editor.feed_byte(*b);
        }
        let mut out = Vec::new();
        let mut last_row = 0;
        render(&mut out, "\u{203a} ", &editor, &mut last_row);
        let s = String::from_utf8(out).unwrap_or_default();
        assert!(s.contains("\u{203a} ab\r\n  cd"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[4C"), "{s:?}");
        assert_eq!(last_row, 1);
        editor.feed_byte(0x01);
        let mut out = Vec::new();
        render(&mut out, "\u{203a} ", &editor, &mut last_row);
        let s = String::from_utf8(out).unwrap_or_default();
        assert!(s.starts_with("\u{1b}[1A\r\u{1b}[J"), "{s:?}");
        assert!(s.ends_with("\r\u{1b}[2C"), "{s:?}");
        assert_eq!(last_row, 0);
    }

    #[test]
    fn render_clears_stale_lines_after_ctrl_c() {
        let mut editor = LineEditor::new(Vec::new());
        for b in b"x\ny" {
            editor.feed_byte(*b);
        }
        let mut out = Vec::new();
        let mut last_row = 0;
        render(&mut out, "\u{203a} ", &editor, &mut last_row);
        assert_eq!(last_row, 1);
        assert_eq!(editor.feed_byte(0x03), Feed::Cleared);
        out.clear();
        render(&mut out, "\u{203a} ", &editor, &mut last_row);
        let s = String::from_utf8(out).unwrap_or_default();
        assert!(s.contains("\u{203a} "), "{s:?}");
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
