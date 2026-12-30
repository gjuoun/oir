const CAPTURE_HALF: usize = 2 << 20;

#[derive(Default)]
pub(crate) struct Capture {
    head: Vec<u8>,
    tail: Vec<u8>,
    skipped: usize,
}

impl Capture {
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        if self.head.len() < CAPTURE_HALF {
            let n = rest.len().min(CAPTURE_HALF - self.head.len());
            self.head.extend_from_slice(&rest[..n]);
            rest = &rest[n..];
        }
        if rest.is_empty() {
            return;
        }
        self.tail.extend_from_slice(rest);
        if self.tail.len() > 2 * CAPTURE_HALF {
            let drop = self.tail.len() - CAPTURE_HALF;
            self.skipped += drop;
            self.tail.drain(..drop);
        }
    }

    pub(crate) fn text(&self) -> Vec<u8> {
        if self.tail.is_empty() {
            return self.head.clone();
        }
        if self.skipped == 0 {
            let mut out = Vec::with_capacity(self.head.len() + self.tail.len());
            out.extend_from_slice(&self.head);
            out.extend_from_slice(&self.tail);
            return out;
        }
        let mut tail: &[u8] = &self.tail;
        while tail.first().is_some_and(|b| (b & 0xC0) == 0x80) {
            tail = &tail[1..];
        }
        let mut out = Vec::with_capacity(self.head.len() + tail.len() + 64);
        out.extend_from_slice(&self.head);
        out.extend_from_slice(
            format!("\n[… {} bytes of output not kept …]\n", self.skipped).as_bytes(),
        );
        out.extend_from_slice(tail);
        out
    }
}
