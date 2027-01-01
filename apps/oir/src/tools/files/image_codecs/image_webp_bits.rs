//! LSB-first bit reader for WebP lossless (VP8L) streams.

pub(crate) struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    nbits: u8,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            nbits: 0,
        }
    }

    fn ensure(&mut self, n: u8) -> Option<()> {
        while self.nbits < n {
            let byte = u64::from(*self.data.get(self.pos)?);
            self.buf |= byte << self.nbits;
            self.nbits += 8;
            self.pos += 1;
        }
        Some(())
    }

    pub(crate) fn peek(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.ensure(n)?;
        Some((self.buf & ((1u64 << n) - 1)) as u32)
    }

    pub(crate) fn consume(&mut self, n: u8) {
        self.buf >>= n;
        self.nbits = self.nbits.saturating_sub(n);
    }

    pub(crate) fn read_bits(&mut self, n: u8) -> Option<u32> {
        let v = self.peek(n)?;
        self.consume(n);
        Some(v)
    }

    pub(crate) fn read_bit(&mut self) -> Option<u32> {
        self.read_bits(1)
    }
}
