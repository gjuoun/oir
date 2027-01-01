//! GIF LZW stream decoder (LSB-first, 12-bit codes, clear/end codes) for
//! the hand-rolled GIF first-frame decoder.

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    nbits: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            nbits: 0,
        }
    }

    fn read(&mut self, size: u8) -> Option<u16> {
        while self.nbits < u32::from(size) {
            let byte = u64::from(*self.data.get(self.pos)?);
            self.pos += 1;
            self.buf |= byte << self.nbits;
            self.nbits += 8;
        }
        let mask = (1u64 << size) - 1;
        let code = (self.buf & mask) as u16;
        self.buf >>= size;
        self.nbits -= u32::from(size);
        Some(code)
    }
}

/// Decode a GIF LZW stream (sub-blocks already concatenated) into exactly
/// `expected` palette indices; `None` on invalid codes or truncation.
pub(super) fn decode(data: &[u8], min_code_size: u8, expected: usize) -> Option<Vec<u8>> {
    if !(1..=11).contains(&min_code_size) {
        return None;
    }
    let clear = 1u16 << min_code_size;
    let end = clear + 1;
    let mut next_code = clear + 2;
    let mut code_size = min_code_size + 1;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut stack = [0u8; 4096];
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(1 << 20));
    let mut prev: Option<u16> = None;
    let mut prev_first = 0u8;
    let mut bits = Bits::new(data);
    while out.len() < expected {
        let Some(code) = bits.read(code_size) else {
            break;
        };
        if code == clear {
            code_size = min_code_size + 1;
            next_code = clear + 2;
            prev = None;
            continue;
        }
        if code == end {
            break;
        }
        let mut sp = 0usize;
        let start = if code < next_code {
            code
        } else if code == next_code {
            let Some(p) = prev else {
                return None;
            };
            stack[0] = prev_first;
            sp = 1;
            p
        } else {
            return None;
        };
        let mut c = start;
        while c >= clear {
            let i = usize::from(c);
            if i >= usize::from(next_code) || sp >= 4096 {
                return None;
            }
            stack[sp] = suffix[i];
            sp += 1;
            c = prefix[i];
        }
        if sp >= 4096 {
            return None;
        }
        stack[sp] = c as u8;
        sp += 1;
        let first = c as u8;
        for j in (0..sp).rev() {
            if out.len() >= expected {
                break;
            }
            out.push(stack[j]);
        }
        if let Some(p) = prev
            && next_code < 4096
        {
            prefix[usize::from(next_code)] = p;
            suffix[usize::from(next_code)] = first;
            if next_code >= (1u16 << code_size) - 1 && code_size < 12 {
                code_size += 1;
            }
            next_code += 1;
        }
        prev = Some(code);
        prev_first = first;
    }
    if out.len() < expected {
        return None;
    }
    out.truncate(expected);
    Some(out)
}
