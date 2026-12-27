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
            b'b' => self.apply(Key::WordLeft),
            b'f' => self.apply(Key::WordRight),
            b'd' => self.apply(Key::KillWordRight),
            0x7f => self.apply(Key::KillWordLeft),
            0x1b => self.escape = Escape::GotEsc,
            _ => {}
        }
        super::Feed::Continue
    }

    pub(super) fn feed_esc_o(&mut self, byte: u8) -> super::Feed {
        self.escape = Escape::Normal;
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
}
