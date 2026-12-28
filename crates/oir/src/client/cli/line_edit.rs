//! Handwritten line-editor state machine for TTY interactive sessions:
//! word jumps (Alt/Ctrl+arrows), cursor movement, kill keys, history.
//! Pure byte-fed logic with no IO; raw-mode glue lives in tty_read.rs
//! and escape-sequence parsing in the key_parse submodule.

#[derive(Clone, Copy, PartialEq)]
enum Escape {
    Normal,
    GotEsc,
    EscO,
    Csi,
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Up,
    Down,
    KillLineLeft,
    KillLineRight,
    KillWordLeft,
    KillWordRight,
    None,
}

#[derive(Debug, PartialEq)]
pub(super) enum Feed {
    Continue,
    Submit,
    /// Ctrl-C on a non-empty buffer: the buffer was cleared, keep editing.
    Cleared,
    /// First Ctrl-C on an empty buffer: show the exit hint, keep editing.
    Armed,
    /// Second Ctrl-C on an empty buffer: exit the prompt loop with 0.
    Cancelled,
    Eof,
}

/// Pure editing state machine: bytes in, no IO (unit-testable).
pub(super) struct LineEditor {
    chars: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    hist_pos: Option<usize>,
    stash: String,
    escape: Escape,
    csi: String,
    utf8: Vec<u8>,
    utf8_need: usize,
    armed: bool,
    pasting: Option<Vec<u8>>,
    single_line: bool,
}

mod key_parse;

impl LineEditor {
    pub(super) fn new(history: Vec<String>) -> Self {
        LineEditor {
            chars: Vec::new(),
            cursor: 0,
            history,
            hist_pos: None,
            stash: String::new(),
            escape: Escape::Normal,
            csi: String::new(),
            utf8: Vec::new(),
            utf8_need: 0,
            armed: false,
            pasting: None,
            single_line: false,
        }
    }

    /// Single-line mode (setup prompts): Enter submits instead of
    /// inserting a newline, and pasted newlines are dropped.
    pub(super) fn set_single_line(&mut self, single_line: bool) {
        self.single_line = single_line;
    }

    pub(super) fn into_history(self) -> Vec<String> {
        self.history
    }

    pub(super) fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(super) fn feed_byte(&mut self, byte: u8) -> Feed {
        if self.pasting.is_some() {
            return self.feed_paste(byte);
        }
        match self.escape {
            Escape::GotEsc => return self.feed_esc(byte),
            Escape::EscO => return self.feed_esc_o(byte),
            Escape::Csi => return self.feed_csi(byte),
            Escape::Normal => {}
        }
        if self.utf8_need > 0 {
            self.utf8.push(byte);
            if self.utf8.len() >= self.utf8_need {
                let bytes = std::mem::take(&mut self.utf8);
                self.utf8_need = 0;
                if let Ok(s) = String::from_utf8(bytes) {
                    for ch in s.chars() {
                        self.apply(Key::Char(ch));
                    }
                }
            }
            return Feed::Continue;
        }
        if byte != 0x03 && byte != 0x1b {
            self.armed = false;
        }
        match byte {
            0x1b => self.escape = Escape::GotEsc,
            0x0a if self.single_line => return self.submit(),
            0x0a => self.apply(Key::Char('\n')),
            0x0d => return self.submit(),
            0x03 => return self.ctrl_c(),
            0x04 => return self.ctrl_d(),
            0x01 => self.apply(Key::Home),
            0x05 => self.apply(Key::End),
            0x0b => self.apply(Key::KillLineRight),
            0x15 => self.apply(Key::KillLineLeft),
            0x17 => self.apply(Key::KillWordLeft),
            0x7f | 0x08 => self.apply(Key::Backspace),
            0x20..=0x7e => self.apply(Key::Char(byte as char)),
            0x80..=0xff => {
                self.utf8_need = utf8_len(byte);
                self.utf8.push(byte);
                if self.utf8_need <= 1 {
                    self.utf8_need = 0;
                    self.utf8.clear();
                }
            }
            _ => {}
        }
        Feed::Continue
    }

    fn submit(&mut self) -> Feed {
        let text = self.text();
        if !text.is_empty() && self.history.last() != Some(&text) {
            self.history.push(text);
        }
        Feed::Submit
    }

    fn word_left(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && !is_word(self.chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(self.chars[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let mut i = self.cursor;
        while i < self.chars.len() && !is_word(self.chars[i]) {
            i += 1;
        }
        while i < self.chars.len() && is_word(self.chars[i]) {
            i += 1;
        }
        i
    }

    fn set_line(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    fn apply(&mut self, key: Key) {
        match key {
            Key::Char(ch) => {
                self.chars.insert(self.cursor, ch);
                self.cursor += 1;
            }
            Key::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.chars.remove(self.cursor);
                }
            }
            Key::Delete => {
                if self.cursor < self.chars.len() {
                    self.chars.remove(self.cursor);
                }
            }
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => {
                if self.cursor < self.chars.len() {
                    self.cursor += 1;
                }
            }
            Key::WordLeft => self.cursor = self.word_left(),
            Key::WordRight => self.cursor = self.word_right(),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.chars.len(),
            Key::KillLineLeft => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            Key::KillLineRight => self.chars.truncate(self.cursor),
            Key::KillWordLeft => {
                let target = self.word_left();
                self.chars.drain(target..self.cursor);
                self.cursor = target;
            }
            Key::KillWordRight => {
                let target = self.word_right();
                self.chars.drain(self.cursor..target);
            }
            Key::Up => self.history_up(),
            Key::Down => self.history_down(),
            Key::None => {}
        }
    }

    fn history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let pos = match self.hist_pos {
            None => {
                self.stash = self.text();
                self.history.len() - 1
            }
            Some(0) => return,
            Some(p) => p - 1,
        };
        self.hist_pos = Some(pos);
        self.set_line(&self.history[pos].clone());
    }

    fn history_down(&mut self) {
        let Some(pos) = self.hist_pos else {
            return;
        };
        if pos + 1 < self.history.len() {
            self.hist_pos = Some(pos + 1);
            self.set_line(&self.history[pos + 1].clone());
        } else {
            self.hist_pos = None;
            self.set_line(&self.stash.clone());
        }
    }
}

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn utf8_len(first: u8) -> usize {
    if first >= 0xf0 {
        4
    } else if first >= 0xe0 {
        3
    } else if first >= 0xc0 {
        2
    } else {
        1
    }
}
