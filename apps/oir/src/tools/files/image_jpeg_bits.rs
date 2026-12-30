#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::comparison_chain,
    clippy::if_same_then_else,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::manual_midpoint,
    clippy::many_single_char_names,
    clippy::match_same_arms,
    clippy::never_loop,
    clippy::question_mark,
    clippy::similar_names,
    clippy::struct_field_names,
    clippy::too_many_arguments,
    clippy::trivially_copy_pass_by_ref
)]

//! JPEG entropy bit reader and canonical Huffman decoder.

pub(crate) struct Bits<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) pos: usize,
    pub(crate) cur: u8,
    pub(crate) bits: u8,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            cur: 0,
            bits: 0,
        }
    }

    pub(crate) fn read_bit(&mut self) -> Option<u32> {
        if self.bits == 0 {
            loop {
                let b = *self.data.get(self.pos)?;
                self.pos += 1;
                if b == 0xFF {
                    let n = *self.data.get(self.pos)?;
                    if n == 0x00 {
                        self.pos += 1;
                        self.cur = 0xFF;
                        break;
                    }
                    return None;
                }
                self.cur = b;
                break;
            }
            self.bits = 8;
        }
        self.bits -= 1;
        Some(u32::from((self.cur >> self.bits) & 1))
    }

    pub(crate) fn read_bits(&mut self, n: u8) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.read_bit()?;
        }
        Some(v)
    }

    pub(crate) fn receive(&mut self, n: u8) -> Option<i32> {
        if n == 0 {
            return Some(0);
        }
        let v = self.read_bits(n)? as i32;
        let vt = 1 << (n - 1);
        Some(if v < vt { v - (1 << n) + 1 } else { v })
    }

    pub(crate) fn restart(&mut self) -> Option<()> {
        loop {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            if b != 0xFF {
                return None;
            }
            let n = *self.data.get(self.pos)?;
            self.pos += 1;
            if n == 0xFF {
                continue;
            }
            if (0xD0..=0xD7).contains(&n) {
                return Some(());
            }
            return None;
        }
    }
}

pub(crate) struct Huff {
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [i32; 17],
    symbols: Vec<u8>,
}

impl Huff {
    pub(crate) fn new(bits: &[u8], symbols: &[u8]) -> Option<Self> {
        let mut mincode = [0i32; 17];
        let mut maxcode = [-1i32; 17];
        let mut valptr = [0i32; 17];
        let mut code = 0i32;
        let mut k = 0i32;
        for len in 1..=16 {
            let c = i32::from(*bits.get(len - 1)?);
            if c > 0 {
                mincode[len] = code;
                valptr[len] = k;
                code = code.checked_add(c)?;
                maxcode[len] = code - 1;
                k = k.checked_add(c)?;
            }
            code = code.checked_shl(1)?;
        }
        Some(Self {
            mincode,
            maxcode,
            valptr,
            symbols: symbols.to_vec(),
        })
    }

    pub(crate) fn decode(&self, br: &mut Bits<'_>) -> Option<u8> {
        let mut code = 0i32;
        for len in 1..=16 {
            code = (code << 1) | br.read_bit()? as i32;
            if code <= self.maxcode[len] {
                let idx = self.valptr[len] + code - self.mincode[len];
                return self.symbols.get(idx as usize).copied();
            }
        }
        None
    }
}
