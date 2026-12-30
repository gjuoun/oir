#![allow(
    clippy::bool_to_int_with_if,
    clippy::cast_possible_wrap,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::option_option,
    clippy::trivially_copy_pass_by_ref
)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::manual_is_multiple_of,
    clippy::similar_names
)]
//! VP8L canonical Huffman tree build and decode (LSB-first codes).

use super::image_webp_bits::Bits;

const CODE_LENGTH_ORDER: [usize; 19] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

pub(crate) struct Huff {
    max_len: u8,
    single: Option<u16>,
    table: Vec<u32>,
}

fn reverse_bits(mut v: u32, len: u8) -> u32 {
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (v & 1);
        v >>= 1;
    }
    r
}

impl Huff {
    fn single(symbol: u16) -> Self {
        Self {
            max_len: 0,
            single: Some(symbol),
            table: Vec::new(),
        }
    }

    pub(crate) fn two(zero: u16, one: u16) -> Self {
        Self {
            max_len: 1,
            single: None,
            table: vec![(1 << 16) | u32::from(zero), (1 << 16) | u32::from(one)],
        }
    }

    pub(crate) fn from_lengths(lengths: &[u16]) -> Option<Self> {
        let mut hist = [0u16; 16];
        let mut num = 0usize;
        for &l in lengths {
            if l > 15 {
                return None;
            }
            hist[l as usize] += 1;
            if l != 0 {
                num += 1;
            }
        }
        if num == 0 {
            return None;
        }
        if num == 1 {
            let sym = lengths.iter().position(|&l| l != 0)?;
            return Some(Self::single(u16::try_from(sym).ok()?));
        }
        let mut max_len = 15u8;
        while max_len > 1 && hist[max_len as usize] == 0 {
            max_len -= 1;
        }
        let mut offsets = [0usize; 16];
        offsets[1] = usize::from(hist[0]);
        let mut used = 0u32;
        for i in 1..usize::from(max_len) {
            offsets[i + 1] = offsets[i] + usize::from(hist[i]);
            used = (used << 1) + u32::from(hist[i]);
        }
        used = (used << 1) + u32::from(hist[usize::from(max_len)]);
        if used != 1u32 << max_len {
            return None;
        }
        let mut next = offsets;
        let mut sorted = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            let slot = *next.get_mut(l as usize)?;
            *sorted.get_mut(slot)? = u16::try_from(sym).ok()?;
            *next.get_mut(l as usize)? = slot + 1;
        }
        let size = 1usize << max_len;
        let mut table = vec![0u32; size];
        let mut code = 0u32;
        let mut pos = usize::from(hist[0]);
        for len in 1..=usize::from(max_len) {
            let count = usize::from(hist[len]);
            for _ in 0..count {
                let sym = *sorted.get(pos)?;
                pos += 1;
                let rev = reverse_bits(code, len as u8) as usize;
                let entry = ((len as u32) << 16) | u32::from(sym);
                let stride = 1usize << len;
                let mut idx = rev;
                while idx < size {
                    *table.get_mut(idx)? = entry;
                    idx += stride;
                }
                code += 1;
            }
            code <<= 1;
        }
        Some(Self {
            max_len,
            single: None,
            table,
        })
    }

    pub(crate) fn decode(&self, br: &mut Bits<'_>) -> Option<u16> {
        if let Some(s) = self.single {
            return Some(s);
        }
        let idx = br.peek(self.max_len)? as usize;
        let entry = *self.table.get(idx)?;
        let len = (entry >> 16) as u8;
        if len == 0 || len > self.max_len {
            return None;
        }
        br.consume(len);
        Some((entry & 0xFFFF) as u16)
    }
}

fn read_code_lengths(br: &mut Bits<'_>, alphabet_size: usize) -> Option<Vec<u16>> {
    let mut code_length_code_lengths = [0u16; 19];
    let num_code_lengths = 4 + br.read_bits(4)? as usize;
    if num_code_lengths > 19 {
        return None;
    }
    for i in 0..num_code_lengths {
        let value = br.read_bits(3)? as u16;
        *code_length_code_lengths.get_mut(*CODE_LENGTH_ORDER.get(i)?)? = value;
    }
    let table = Huff::from_lengths(&code_length_code_lengths)?;
    let max_symbol = if br.read_bit()? == 1 {
        let length_nbits = (2 + 2 * br.read_bits(3)?) as u8;
        let max_minus_two = br.read_bits(length_nbits)? as usize;
        if max_minus_two > alphabet_size.saturating_sub(2) {
            return None;
        }
        2 + max_minus_two
    } else {
        alphabet_size
    };
    let mut code_lengths = vec![0u16; alphabet_size];
    let mut prev_code_len = 8u16;
    let mut symbol = 0usize;
    let mut remaining = max_symbol;
    while symbol < alphabet_size && remaining > 0 {
        remaining -= 1;
        let code_len = table.decode(br)?;
        if code_len < 16 {
            *code_lengths.get_mut(symbol)? = code_len;
            symbol += 1;
            if code_len != 0 {
                prev_code_len = code_len;
            }
        } else {
            let (extra_bits, repeat_offset) = match code_len {
                16 => (2u8, 3usize),
                17 => (3, 3),
                18 => (7, 11),
                _ => return None,
            };
            let repeat = br.read_bits(extra_bits)? as usize + repeat_offset;
            if symbol + repeat > alphabet_size {
                return None;
            }
            let length = if code_len == 16 { prev_code_len } else { 0 };
            for slot in code_lengths.iter_mut().skip(symbol).take(repeat) {
                *slot = length;
            }
            symbol += repeat;
        }
    }
    Some(code_lengths)
}

pub(crate) fn read_huffman_code(br: &mut Bits<'_>, alphabet_size: usize) -> Option<Huff> {
    if br.read_bit()? == 1 {
        let num_symbols = br.read_bit()? + 1;
        let is_first_8bits = br.read_bit()?;
        let zero_symbol = br.read_bits(1 + 7 * is_first_8bits as u8)? as usize;
        if zero_symbol >= alphabet_size {
            return None;
        }
        if num_symbols == 1 {
            return Some(Huff::single(zero_symbol as u16));
        }
        let one_symbol = br.read_bits(8)? as usize;
        if one_symbol >= alphabet_size {
            return None;
        }
        return Some(Huff::two(zero_symbol as u16, one_symbol as u16));
    }
    let lengths = read_code_lengths(br, alphabet_size)?;
    Huff::from_lengths(&lengths)
}
