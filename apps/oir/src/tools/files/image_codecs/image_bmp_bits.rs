//! BMP bitfield masks, little-endian cursor and palettized row unpacking.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Bitfield {
    shift: u32,
    len: u32,
}

impl Bitfield {
    fn from_mask(mask: u32, max_len: u32) -> Option<Self> {
        if mask == 0 {
            return Some(Self { shift: 0, len: 0 });
        }
        let mut shift = mask.trailing_zeros();
        let mut len = (!(mask >> shift)).trailing_zeros();
        if len != mask.count_ones() {
            return None;
        }
        if len + shift > max_len {
            return None;
        }
        if len > 8 {
            shift += len - 8;
            len = 8;
        }
        Some(Self { shift, len })
    }

    fn read(&self, data: u32) -> u8 {
        let d = data >> self.shift;
        match self.len {
            1 => ((d & 1) * 0xff) as u8,
            2 => ((d & 3) * 0x55) as u8,
            3 => LOOKUP3[(d & 7) as usize],
            4 => LOOKUP4[(d & 0xf) as usize],
            5 => LOOKUP5[(d & 0x1f) as usize],
            6 => LOOKUP6[(d & 0x3f) as usize],
            7 => (((d & 0x7f) << 1) | ((d & 0x7f) >> 6)) as u8,
            8 => (d & 0xff) as u8,
            _ => 0,
        }
    }
}

static LOOKUP3: [u8; 8] = [0, 36, 73, 109, 146, 182, 219, 255];
static LOOKUP4: [u8; 16] = [
    0, 17, 34, 51, 68, 85, 102, 119, 136, 153, 170, 187, 204, 221, 238, 255,
];
static LOOKUP5: [u8; 32] = [
    0, 8, 16, 25, 33, 41, 49, 58, 66, 74, 82, 90, 99, 107, 115, 123, 132, 140, 148, 156, 165, 173,
    181, 189, 197, 206, 214, 222, 230, 239, 247, 255,
];
static LOOKUP6: [u8; 64] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 45, 49, 53, 57, 61, 65, 69, 73, 77, 81, 85, 89, 93,
    97, 101, 105, 109, 113, 117, 121, 125, 130, 134, 138, 142, 146, 150, 154, 158, 162, 166, 170,
    174, 178, 182, 186, 190, 194, 198, 202, 206, 210, 215, 219, 223, 227, 231, 235, 239, 243, 247,
    251, 255,
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Bitfields {
    r: Bitfield,
    g: Bitfield,
    b: Bitfield,
    a: Bitfield,
}

pub(super) const R5G5B5: Bitfields = Bitfields {
    r: Bitfield { shift: 10, len: 5 },
    g: Bitfield { shift: 5, len: 5 },
    b: Bitfield { shift: 0, len: 5 },
    a: Bitfield { shift: 0, len: 0 },
};

impl Bitfields {
    pub(super) fn from_mask(
        r_mask: u32,
        g_mask: u32,
        b_mask: u32,
        a_mask: u32,
        max_len: u32,
    ) -> Option<Self> {
        let bf = Self {
            r: Bitfield::from_mask(r_mask, max_len)?,
            g: Bitfield::from_mask(g_mask, max_len)?,
            b: Bitfield::from_mask(b_mask, max_len)?,
            a: Bitfield::from_mask(a_mask, max_len)?,
        };
        if bf.r.len == 0 || bf.g.len == 0 || bf.b.len == 0 {
            return None;
        }
        Some(bf)
    }

    pub(super) fn is_rgb888(&self) -> bool {
        self.r == Bitfield { shift: 24, len: 8 }
            && self.g == Bitfield { shift: 16, len: 8 }
            && self.b == Bitfield { shift: 8, len: 8 }
            && self.a.len == 0
    }

    pub(super) fn is_rgba888(&self) -> bool {
        self.r == Bitfield { shift: 16, len: 8 }
            && self.g == Bitfield { shift: 8, len: 8 }
            && self.b == Bitfield { shift: 0, len: 8 }
            && self.a == Bitfield { shift: 24, len: 8 }
    }

    pub(super) fn read(&self, data: u32) -> [u8; 4] {
        let a = if self.a.len != 0 {
            self.a.read(data)
        } else {
            0xff
        };
        [self.r.read(data), self.g.read(data), self.b.read(data), a]
    }
}

pub(super) struct Cursor<'a> {
    pub(super) data: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> Cursor<'a> {
    pub(super) fn u8(&mut self) -> Option<u8> {
        let v = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(v)
    }

    pub(super) fn u16(&mut self) -> Option<u16> {
        let end = self.pos.checked_add(2)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub(super) fn i32le(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }

    pub(super) fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }

    pub(super) fn skip(&mut self, n: usize) -> Option<()> {
        self.bytes(n).map(|_| ())
    }
}

/// Expand one palettized row of indices into RGBA pixels.
pub(super) fn unpack_row(
    indices: &[u8],
    bit_count: u16,
    palette: &[[u8; 3]; 256],
    row: &mut [u8],
) -> Option<()> {
    let mut out = row.chunks_exact_mut(4);
    let put = |pixel: &mut [u8], idx: usize| {
        let rgb = palette[idx];
        pixel[0] = rgb[0];
        pixel[1] = rgb[1];
        pixel[2] = rgb[2];
    };
    match bit_count {
        1 => {
            for &b in indices {
                let mut bit = 0x80u8;
                loop {
                    let Some(p) = out.next() else {
                        return Some(());
                    };
                    put(p, usize::from(b & bit != 0));
                    bit >>= 1;
                    if bit == 0 {
                        break;
                    }
                }
            }
        }
        2 => {
            for &b in indices {
                for shift in [6u8, 4, 2, 0] {
                    let Some(p) = out.next() else {
                        return Some(());
                    };
                    put(p, usize::from((b >> shift) & 3));
                }
            }
        }
        4 => {
            for &b in indices {
                for nib in [b >> 4, b & 0x0f] {
                    let Some(p) = out.next() else {
                        return Some(());
                    };
                    put(p, usize::from(nib));
                }
            }
        }
        8 => {
            for &i in indices {
                let Some(p) = out.next() else {
                    return Some(());
                };
                put(p, usize::from(i));
            }
        }
        _ => return None,
    }
    Some(())
}
