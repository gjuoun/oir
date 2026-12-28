//! Escape-sequence parsing for the line editor (Alt/Ctrl arrows, CSI,
//! SS3). Unknown sequences are ignored rather than inserted as text.

use super::{Escape, Key, LineEditor};

impl LineEditor {
    pub(super) fn feed_esc(&mut self, byte: u8) -> super::Feed {
        self.escape = Escape::Normal;
        match byte {
            b'[' => {
                self.escape = Escape::Csi;
                self.csi.clear();
            }
            b'O' => self.escape = Escape::EscO,
            b'b' => {
                self.armed = false;
                self.apply(Key::WordLeft);
            }
            b'f' => {
                self.armed = false;
                self.apply(Key::WordRight);
            }
            b'd' => {
                self.armed = false;
                self.apply(Key::KillWordRight);
            }
            0x7f => {
                self.armed = false;
                self.apply(Key::KillWordLeft);
            }
            0x1b => {
                self.armed = false;
                self.escape = Escape::GotEsc;
            }
            _ => self.armed = false,
        }
        super::Feed::Continue
    }

    pub(super) fn feed_esc_o(&mut self, byte: u8) -> super::Feed {
        self.escape = Escape::Normal;
        self.armed = false;
        self.apply(match byte {
            b'A' => Key::Up,
            b'B' => Key::Down,
            b'C' => Key::Right,
            b'D' => Key::Left,
            b'H' => Key::Home,
            b'F' => Key::End,
            _ => Key::None,
        });
        super::Feed::Continue
    }

    pub(super) fn feed_csi(&mut self, byte: u8) -> super::Feed {
        if (0x30..=0x3f).contains(&byte) {
            self.csi.push(byte as char);
            return super::Feed::Continue;
        }
        self.escape = Escape::Normal;
        if !(0x40..=0x7e).contains(&byte) {
            return super::Feed::Continue;
        }
        let mut parts = self.csi.split(';');
        let code: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let modifier: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
        if byte == b'u' {
            return self.feed_csi_u(code, modifier);
        }
        self.armed = false;
        if byte == b'~' && code == 200 {
            self.pasting = Some(Vec::new());
            return super::Feed::Continue;
        }
        let word = modifier > 1 && (modifier - 1) & 0b110 != 0;
        self.apply(match byte {
            b'A' => Key::Up,
            b'B' => Key::Down,
            b'C' if word => Key::WordRight,
            b'C' => Key::Right,
            b'D' if word => Key::WordLeft,
            b'D' => Key::Left,
            b'H' => Key::Home,
            b'F' => Key::End,
            b'~' => match code {
                1 | 7 => Key::Home,
                3 if word => Key::KillWordRight,
                3 => Key::Delete,
                4 | 8 => Key::End,
                _ => Key::None,
            },
            _ => Key::None,
        });
        super::Feed::Continue
    }

    /// Kitty/CSI-u keys (Enter vs Shift+Enter, Ctrl+letters, Backspace).
    pub(super) fn feed_csi_u(&mut self, code: u32, modifier: u32) -> super::Feed {
        let bits = modifier.saturating_sub(1);
        let ctrl = bits & 4 != 0;
        let shift = bits & 1 != 0;
        let letter = match code {
            65..=90 | 97..=122 => u8::try_from(code).ok().map(|b| b.to_ascii_lowercase()),
            _ => None,
        };
        if ctrl && let Some(letter) = letter {
            if letter == b'c' {
                return self.ctrl_c();
            }
            self.armed = false;
            let key = match letter {
                b'd' => return self.ctrl_d(),
                b'j' => return self.insert_newline(),
                b'a' => Key::Home,
                b'e' => Key::End,
                b'h' => Key::Backspace,
                b'k' => Key::KillLineRight,
                b'u' => Key::KillLineLeft,
                b'w' => Key::KillWordLeft,
                _ => Key::None,
            };
            self.apply(key);
            return super::Feed::Continue;
        }
        self.armed = false;
        match (code, shift) {
            (13, true) => self.insert_newline(),
            (13, false) => self.submit(),
            (127 | 8, _) => {
                self.apply(Key::Backspace);
                super::Feed::Continue
            }
            _ => super::Feed::Continue,
        }
    }
}

impl LineEditor {
    pub(super) fn ctrl_c(&mut self) -> super::Feed {
        if !self.chars.is_empty() {
            self.chars.clear();
            self.cursor = 0;
            self.armed = false;
            super::Feed::Cleared
        } else if self.armed {
            self.armed = false;
            super::Feed::Cancelled
        } else {
            self.armed = true;
            super::Feed::Armed
        }
    }

    pub(super) fn ctrl_d(&mut self) -> super::Feed {
        if self.chars.is_empty() {
            return super::Feed::Eof;
        }
        self.apply(Key::Delete);
        super::Feed::Continue
    }

    pub(super) fn insert_newline(&mut self) -> super::Feed {
        if self.single_line {
            return self.submit();
        }
        self.armed = false;
        self.apply(Key::Char('\n'));
        super::Feed::Continue
    }

    pub(super) fn feed_paste(&mut self, byte: u8) -> super::Feed {
        let Some(buf) = self.pasting.as_mut() else {
            return super::Feed::Continue;
        };
        buf.push(byte);
        if !buf.ends_with(b"\x1b[201~") {
            return super::Feed::Continue;
        }
        let raw = self.pasting.take().unwrap_or_default();
        let payload = raw.strip_suffix(b"\x1b[201~").unwrap_or(&raw);
        self.insert_paste(payload);
        super::Feed::Continue
    }

    fn insert_paste(&mut self, payload: &[u8]) {
        let text = String::from_utf8_lossy(payload);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let chars: Vec<char> = normalized
            .chars()
            .filter(|c| !self.single_line || *c != '\n')
            .collect();
        let n = chars.len();
        self.chars.splice(self.cursor..self.cursor, chars);
        self.cursor += n;
        self.armed = false;
    }
}
