//! Raw-mode IO glue for the interactive line editor. No unsafe code:
//! raw mode is entered and restored by invoking `stty` (saving with
//! `-g`) from safe Rust. When setup fails, the caller falls back to
//! the cooked read_line path.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use super::line_edit::{Feed, LineEditor};

/// What one submitted editor session produced.
pub(super) enum ReadOutcome {
    Line(String),
    Cancelled,
    Eof,
}

/// Saved terminal state, restored on drop (or explicitly before return).
struct RawGuard {
    saved: Option<String>,
}

impl RawGuard {
    fn enable() -> Option<Self> {
        let saved = stty_capture("-g")?;
        let mut guard = RawGuard { saved: Some(saved) };
        if !stty_apply(&[
            "-echo", "-icanon", "-isig", "-opost", "min", "1", "time", "0",
        ]) {
            guard.restore();
            return None;
        }
        Some(guard)
    }

    fn restore(&mut self) {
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

fn render(out: &mut impl Write, prompt: &str, editor: &LineEditor) {
    let column = prompt.chars().count() + editor.cursor();
    let _ = write!(out, "\r\u{1b}[K{prompt}{}", editor.text());
    let _ = write!(out, "\r\u{1b}[{column}C");
    let _ = out.flush();
}

/// Reads one line in raw mode. `None` when raw setup fails (caller falls
/// back to the cooked path). The terminal is always restored before this
/// returns, and `history` is updated with the submitted line.
pub(super) fn read_line_tty(prompt: &str, history: &mut Vec<String>) -> Option<ReadOutcome> {
    let mut guard = RawGuard::enable()?;
    let mut editor = LineEditor::new(std::mem::take(history));
    let mut input = std::io::stdin().lock().bytes();
    let mut out = std::io::stdout().lock();
    render(&mut out, prompt, &editor);
    let outcome = loop {
        match input.next() {
            None | Some(Err(_)) => break ReadOutcome::Eof,
            Some(Ok(byte)) => match editor.feed_byte(byte) {
                Feed::Continue => render(&mut out, prompt, &editor),
                Feed::Submit => break ReadOutcome::Line(editor.text()),
                Feed::Cancelled => break ReadOutcome::Cancelled,
                Feed::Eof => break ReadOutcome::Eof,
            },
        }
    };
    let _ = write!(out, "\r\n");
    let _ = out.flush();
    drop(out);
    guard.restore();
    *history = editor.into_history();
    Some(outcome)
}
